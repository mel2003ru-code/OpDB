//! TASK-151: SSTable point get must skip decoding the whole block when the
//! key is absent, while preserving results and corruption reporting.

use opdb_core::lsm::sstable::{write_sstable, SsTable};
use opdb_core::Error;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "opdb-task-151-{}-{}-{}",
        tag,
        std::process::id(),
        nanos
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn key_of(i: usize) -> Vec<u8> {
    format!("key-{:06}", i).into_bytes()
}

fn mixed_entries(n: usize) -> Vec<(Vec<u8>, Option<Vec<u8>>)> {
    let mut entries = Vec::with_capacity(n);
    for i in 0..n {
        let key = key_of(i);
        let value = match i % 7 {
            0 => None, // tombstone
            1 => Some(Vec::new()),
            2 => Some(vec![b'x'; 1]),
            3 => Some(vec![b'y'; 17]),
            4 => Some(vec![b'z'; 64]),
            5 => Some(vec![b'w'; 256]),
            _ => Some(vec![b'v'; 1024]),
        };
        entries.push((key, value));
    }
    entries
}

fn reference(entries: &[(Vec<u8>, Option<Vec<u8>>)]) -> BTreeMap<Vec<u8>, Option<Vec<u8>>> {
    entries.iter().cloned().collect()
}

#[test]
fn point_get_absent_present_tombstone_and_corrupt() {
    let dir = temp_dir("basic");
    let path = dir.join("basic.sst");
    let entries = mixed_entries(2000);
    write_sstable(&path, &entries).expect("write sstable");
    let table = SsTable::open(&path).expect("open sstable");
    let oracle = reference(&entries);

    // (1) key below the first key of the table
    let below = b"aaa-below-first".to_vec();
    assert!(below < entries[0].0);
    assert_eq!(table.get(&below).expect("get below"), None);
    assert_eq!(oracle.get(&below), None);

    // (1) key between two stored keys in the same block
    let mut between_checked = 0usize;
    for i in 0..entries.len() - 1 {
        let a = &entries[i].0;
        let b = &entries[i + 1].0;
        let mut mid = a.clone();
        mid.push(b'~');
        if mid > *a && mid < *b {
            assert_eq!(table.get(&mid).expect("get between"), None, "between {:?} and {:?}", a, b);
            assert_eq!(oracle.get(&mid), None);
            between_checked += 1;
            if between_checked >= 50 {
                break;
            }
        }
    }
    assert!(between_checked > 0, "expected at least one between-key probe");

    // (1) every stored key returns its value
    for (key, value) in &entries {
        let got = table.get(key).expect("get stored");
        assert_eq!(got.as_ref(), Some(value), "stored key {:?}", key);
        assert_eq!(oracle.get(key), Some(value));
    }

    // (2) stored tombstone key returns Ok(Some(None))
    let tombstone_key = entries.iter().find(|(_, v)| v.is_none()).expect("tombstone").0.clone();
    assert_eq!(table.get(&tombstone_key).expect("get tombstone"), Some(None));

    // (4) results match the reference BTreeMap for a 2000-key table with mixed sizes
    for i in 0..entries.len() {
        let key = key_of(i);
        assert_eq!(table.get(&key).expect("get mixed"), oracle.get(&key).cloned());
    }
    for probe in [b"key-".to_vec(), b"key-000000~".to_vec(), b"key-000500~".to_vec(), b"zzz".to_vec()] {
        assert_eq!(table.get(&probe).expect("get probe"), oracle.get(&probe).cloned());
    }

    drop(table);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn corrupted_block_after_header_is_not_a_silent_miss() {
    let dir = temp_dir("corrupt");
    let path = dir.join("corrupt.sst");
    let entries = mixed_entries(200);
    write_sstable(&path, &entries).expect("write sstable");

    // Corrupt a byte inside the first block body, after its entry header.
    let mut bytes = fs::read(&path).expect("read sstable");
    assert!(bytes.len() > 64);
    let target = 20usize;
    bytes[target] ^= 0xff;
    fs::write(&path, &bytes).expect("write corrupted sstable");

    let table = SsTable::open(&path).expect("open still validates footer/index only");
    let probe = entries[0].0.clone();
    match table.get(&probe) {
        Err(Error::Corrupt { .. }) | Err(Error::BadMagic) => {}
        other => panic!("expected Corrupt or BadMagic, got {:?}", other),
    }

    drop(table);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn absent_lookup_in_populated_block_skips_full_decode() {
    let dir = temp_dir("perf");
    let path = dir.join("perf.sst");
    let n = 2000usize;
    let entries: Vec<(Vec<u8>, Option<Vec<u8>>)> = (0..n)
        .map(|i| (key_of(i), Some(vec![b'q'; 256])))
        .collect();
    write_sstable(&path, &entries).expect("write perf sstable");
    let table = SsTable::open(&path).expect("open perf sstable");

    // Absent keys that fall inside populated blocks: between consecutive keys.
    let probes: Vec<Vec<u8>> = (0..5000usize)
        .map(|i| {
            let idx = (i * 37) % (n - 1);
            let mut k = entries[idx].0.clone();
            k.push(b'~');
            k
        })
        .collect();

    // Warm up so the measurement is not dominated by first-touch effects.
    for p in probes.iter().take(100) {
        assert_eq!(table.get(p).expect("warmup get"), None);
    }

    let start = Instant::now();
    for p in &probes {
        assert_eq!(table.get(p).expect("timed get"), None);
    }
    let elapsed = start.elapsed();
    let per_lookup_ns = elapsed.as_nanos() / probes.len() as u128;
    println!("TASK-151 absent lookup: {} ns/lookup over {} lookups", per_lookup_ns, probes.len());

    // Generous fixed ceiling: a full 256-byte-value block decode per lookup
    // would be far slower than this on the test machine.
    const CEILING_NS: u128 = 50_000;
    assert!(
        per_lookup_ns < CEILING_NS,
        "absent lookup took {} ns, expected below {} ns",
        per_lookup_ns,
        CEILING_NS
    );

    drop(table);
    let _ = fs::remove_dir_all(&dir);
}
