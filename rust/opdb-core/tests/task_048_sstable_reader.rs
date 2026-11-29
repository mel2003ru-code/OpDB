use opdb_core::lsm::sstable::{write_sstable, SsTable};
use opdb_core::Error;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

type Entry = (Vec<u8>, Option<Vec<u8>>);

fn tmp(name: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("opdb-core-test-{}-{}", std::process::id(), name));
    let _ = fs::remove_file(&p);
    p
}

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

fn sorted_entries(n: usize, value_len: u64, seed: u64) -> Vec<Entry> {
    let mut rng = Lcg(seed);
    (0..n)
        .map(|i| {
            let key = format!("key{:06}", i * 2).into_bytes();
            let value = match rng.next() % 6 {
                0 => None,
                1 => Some(Vec::new()),
                _ => Some((0..rng.next() % (value_len + 1)).map(|_| (rng.next() % 256) as u8).collect()),
            };
            (key, value)
        })
        .collect()
}

#[test]
fn get_and_iter_all_agree_with_the_model() {
    let input = sorted_entries(500, 60, 9);
    let model: BTreeMap<Vec<u8>, Option<Vec<u8>>> = input.iter().cloned().collect();
    let p = tmp("t048-model");
    write_sstable(&p, &input).unwrap();
    let t = SsTable::open(&p).unwrap();
    assert_eq!(t.len(), 500);
    assert_eq!(t.iter_all().unwrap(), input);
    for (k, v) in &model {
        assert_eq!(t.get(k).unwrap(), Some(v.clone()), "{:?}", String::from_utf8_lossy(k));
    }
    // absent keys: between existing keys, below the first, above the last
    for k in ["key000001", "key000501", "a", "zzz", "key"] {
        assert_eq!(t.get(k.as_bytes()).unwrap(), None, "{k}");
    }
    drop(t);
    fs::remove_file(&p).unwrap();
}

#[test]
fn an_empty_table_opens_and_answers_nothing() {
    let p = tmp("t048-empty");
    write_sstable(&p, &[]).unwrap();
    let t = SsTable::open(&p).unwrap();
    assert!(t.is_empty());
    assert_eq!(t.get(b"a").unwrap(), None);
    assert_eq!(t.iter_all().unwrap(), vec![]);
    drop(t);
    fs::remove_file(&p).unwrap();
}

#[test]
fn flipping_any_single_byte_never_returns_a_wrong_value() {
    // about 30 entries of 300 bytes: three data blocks
    let input: Vec<Entry> = (0..30)
        .map(|i| {
            let key = format!("k{:03}", i).into_bytes();
            let value = if i % 7 == 3 { None } else { Some(vec![(i % 250) as u8; 300]) };
            (key, value)
        })
        .collect();
    let src = tmp("t048-flip-src");
    write_sstable(&src, &input).unwrap();
    let good = fs::read(&src).unwrap();
    let absent: Vec<Vec<u8>> = vec![b"k0005".to_vec(), b"a".to_vec(), b"zz".to_vec()];
    let p = tmp("t048-flip");
    let mut detected = 0usize;
    let mut tested = 0usize;
    // Every structural byte (the first 40, and the index and footer at the end) plus every 9th data byte:
    // a full sweep of all ~9.5k bytes costs minutes on the small CI host.
    for i in 0..good.len() {
        if !(i < 40 || i >= good.len().saturating_sub(300) || i % 9 == 0) {
            continue;
        }
        tested += 1;
        let mut bad = good.clone();
        bad[i] ^= 0xFF;
        fs::write(&p, &bad).unwrap();
        let table = match SsTable::open(&p) {
            Ok(t) => t,
            Err(_) => {
                detected += 1;
                continue;
            }
        };
        let mut any_error = false;
        for (k, v) in &input {
            match table.get(k) {
                Ok(got) => assert_eq!(got, Some(v.clone()), "byte {i}: wrong value for {:?}", k),
                Err(_) => any_error = true,
            }
        }
        for k in &absent {
            match table.get(k) {
                Ok(got) => assert_eq!(got, None, "byte {i}: invented a value"),
                Err(_) => any_error = true,
            }
        }
        match table.iter_all() {
            Ok(all) => assert_eq!(all, input, "byte {i}: iter_all returned different data"),
            Err(_) => any_error = true,
        }
        assert!(any_error, "byte {i}: damage was not detected at all");
        detected += 1;
        drop(table);
    }
    assert_eq!(detected, tested);
    assert!(tested > 800, "sampled too few bytes: {tested}");
    fs::remove_file(&p).unwrap();
    fs::remove_file(&src).unwrap();
}

#[test]
fn a_truncated_file_is_an_error_at_every_length() {
    let input = sorted_entries(40, 80, 3);
    let src = tmp("t048-trunc-src");
    write_sstable(&src, &input).unwrap();
    let good = fs::read(&src).unwrap();
    let p = tmp("t048-trunc");
    for len in 0..good.len() {
        fs::write(&p, &good[..len]).unwrap();
        assert!(SsTable::open(&p).is_err(), "length {len}");
    }
    fs::remove_file(&p).unwrap();
    fs::remove_file(&src).unwrap();
}

#[test]
fn error_kinds_for_header_damage_are_explicit() {
    let src = tmp("t048-kinds");
    write_sstable(&src, &[(b"a".to_vec(), Some(b"1".to_vec()))]).unwrap();
    let mut bytes = fs::read(&src).unwrap();
    let f = bytes.len() - 36;
    bytes[f] ^= 0xFF;
    fs::write(&src, &bytes).unwrap();
    assert!(matches!(SsTable::open(&src), Err(Error::BadMagic)));
    bytes[f] ^= 0xFF;
    bytes[f + 8] = 7;
    fs::write(&src, &bytes).unwrap();
    assert!(matches!(SsTable::open(&src), Err(Error::UnsupportedVersion(7))));
    fs::remove_file(&src).unwrap();
}
