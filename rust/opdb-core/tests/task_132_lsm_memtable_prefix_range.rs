//! TASK-132: memtable prefix range scans.
//!
//! `Db::scan` and the memtable part of `Db::scan_limit` must return exactly the
//! live entries whose key starts with the prefix, in byte order, without walking
//! unrelated memtable keys. Every phase is checked against independent
//! `BTreeMap` oracles: one for the memtable alone (`Db::scan` is memtable-only)
//! and one for the complete database view (`Db::scan_limit`).

use opdb_core::lsm::db::Db;
use opdb_core::lsm::SyncPolicy;
use opdb_core::Op;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "opdb-task132-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Independent oracle: a plain ordered map of live values.
#[derive(Default, Clone)]
struct Oracle {
    map: BTreeMap<Vec<u8>, Vec<u8>>,
}

impl Oracle {
    fn put(&mut self, key: &[u8], value: &[u8]) {
        self.map.insert(key.to_vec(), value.to_vec());
    }

    fn delete(&mut self, key: &[u8]) {
        self.map.remove(key);
    }

    fn clear(&mut self) {
        self.map.clear();
    }

    fn scan(&self, prefix: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
        self.map
            .iter()
            .filter(|(k, _)| k.starts_with(prefix))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    fn scan_limit(&self, prefix: &[u8], limit: usize) -> Vec<(Vec<u8>, Vec<u8>)> {
        self.scan(prefix).into_iter().take(limit).collect()
    }
}

fn key(prefix: &[u8], n: u32) -> Vec<u8> {
    let mut k = prefix.to_vec();
    k.extend_from_slice(&n.to_be_bytes());
    k
}

fn value(tag: &str, n: u32) -> Vec<u8> {
    format!("{tag}-{n}").into_bytes()
}

/// Prefixes covering binary, empty, absent and 0xff cases.
fn prefixes() -> Vec<Vec<u8>> {
    vec![
        Vec::new(),
        vec![0x00],
        vec![0x00, 0x01],
        vec![0x01],
        vec![0x7f, 0xff],
        vec![0x80],
        vec![0xfe],
        vec![0xff],
        vec![0xff, 0x00],
        vec![0xff, 0xff],
        vec![0xff, 0xff, 0xff],
        b"absent".to_vec(),
        b"p".to_vec(),
        b"p/".to_vec(),
        b"p/absent".to_vec(),
        b"q".to_vec(),
    ]
}

/// Keys before, inside and after every interesting prefix.
fn seed_keys() -> Vec<Vec<u8>> {
    let mut keys: Vec<Vec<u8>> = Vec::new();
    for p in [
        &b""[..],
        &b"a"[..],
        &b"p"[..],
        &b"p/"[..],
        &b"p/x"[..],
        &b"q"[..],
        &b"z"[..],
    ] {
        for n in 0..6u32 {
            keys.push(key(p, n));
        }
    }
    keys.push(vec![0x00]);
    keys.push(vec![0x00, 0x00]);
    keys.push(vec![0x00, 0x01, 0x00]);
    keys.push(vec![0x01]);
    keys.push(vec![0x7f, 0xff, 0x00]);
    keys.push(vec![0x80, 0x00]);
    keys.push(vec![0xfe, 0x00]);
    keys.push(vec![0xff]);
    keys.push(vec![0xff, 0x00, 0x00]);
    keys.push(vec![0xff, 0xff, 0x00]);
    keys.push(vec![0xff, 0xff, 0xff, 0x00]);
    keys.sort();
    keys.dedup();
    keys
}

/// `Db::scan` is memtable-only: compare it with the memtable oracle.
/// `Db::scan_limit` merges tables and memtable: compare it with the full oracle.
fn assert_scan_matches(
    db: &Db,
    mem_oracle: &Oracle,
    full_oracle: &Oracle,
    phase: &str,
) {
    for prefix in prefixes() {
        let expected = mem_oracle.scan(&prefix);
        let got = db.scan(&prefix);
        assert_eq!(
            got, expected,
            "{phase}: Db::scan mismatch for prefix {prefix:02x?}"
        );
        for limit in [0usize, 1, 2, 3, 7, 64, usize::MAX] {
            let expected = full_oracle.scan_limit(&prefix, limit);
            let got = db.scan_limit(&prefix, limit).unwrap();
            assert_eq!(
                got, expected,
                "{phase}: Db::scan_limit mismatch for prefix {prefix:02x?} limit {limit}"
            );
        }
    }
}

#[test]
fn scan_and_scan_limit_match_oracle_across_phases() {
    let dir = Temp::new("phases");
    let mut db = Db::open(&dir.0, SyncPolicy::Never).unwrap();
    let mut mem_oracle = Oracle::default();
    let mut full_oracle = Oracle::default();

    // Phase 1: empty memtable, empty database.
    assert_scan_matches(&db, &mem_oracle, &full_oracle, "empty");

    // Phase 2: puts, overwrites and tombstones in the memtable.
    let keys = seed_keys();
    for (i, k) in keys.iter().enumerate() {
        let v = value("v1", i as u32);
        db.put(k, &v).unwrap();
        mem_oracle.put(k, &v);
        full_oracle.put(k, &v);
    }
    assert_scan_matches(&db, &mem_oracle, &full_oracle, "after puts");

    // Overwrites of existing keys and tombstones for both present and absent keys.
    for (i, k) in keys.iter().enumerate().step_by(3) {
        let v = value("v2", i as u32);
        db.put(k, &v).unwrap();
        mem_oracle.put(k, &v);
        full_oracle.put(k, &v);
    }
    for (i, k) in keys.iter().enumerate().step_by(4) {
        db.delete(k).unwrap();
        mem_oracle.delete(k);
        full_oracle.delete(k);
    }
    for k in [&b"never-existed"[..], &b"p/absent"[..], &[0xff, 0xff, 0xff, 0xff][..]] {
        db.delete(k).unwrap();
        mem_oracle.delete(k);
        full_oracle.delete(k);
    }
    assert_scan_matches(
        &db,
        &mem_oracle,
        &full_oracle,
        "after overwrites and tombstones",
    );

    // Phase 3: flush, then more memtable writes on top of persisted tables.
    db.flush().unwrap();
    assert_eq!(db.table_count(), 1);
    // The memtable is now empty; the full database view is unchanged.
    mem_oracle.clear();
    assert_scan_matches(&db, &mem_oracle, &full_oracle, "after flush");

    for (i, k) in keys.iter().enumerate().step_by(5) {
        let v = value("v3", i as u32);
        db.put(k, &v).unwrap();
        mem_oracle.put(k, &v);
        full_oracle.put(k, &v);
    }
    for (i, k) in keys.iter().enumerate().step_by(7) {
        db.delete(k).unwrap();
        mem_oracle.delete(k);
        full_oracle.delete(k);
    }
    assert_scan_matches(
        &db,
        &mem_oracle,
        &full_oracle,
        "after flush plus memtable writes",
    );

    // Phase 4: second flush, then reopen and check again.
    db.flush().unwrap();
    assert_eq!(db.table_count(), 2);
    mem_oracle.clear();
    assert_scan_matches(&db, &mem_oracle, &full_oracle, "after second flush");
    db.close().unwrap();
    drop(db);

    let mut db = Db::open(&dir.0, SyncPolicy::Never).unwrap();
    assert_eq!(db.table_count(), 2);
    // Reopen replays no WAL batches: the memtable is empty again.
    mem_oracle.clear();
    assert_scan_matches(&db, &mem_oracle, &full_oracle, "after reopen");

    // Phase 5: writes after reopen, then another reopen.
    for (i, k) in keys.iter().enumerate().step_by(6) {
        let v = value("v4", i as u32);
        db.put(k, &v).unwrap();
        mem_oracle.put(k, &v);
        full_oracle.put(k, &v);
    }
    db.delete(&key(b"p/", 1)).unwrap();
    mem_oracle.delete(&key(b"p/", 1));
    full_oracle.delete(&key(b"p/", 1));
    assert_scan_matches(
        &db,
        &mem_oracle,
        &full_oracle,
        "after reopen plus writes",
    );
    db.close().unwrap();
    drop(db);

    let db = Db::open(&dir.0, SyncPolicy::Never).unwrap();
    // The unflushed WAL batch is replayed into the memtable on reopen.
    assert_scan_matches(&db, &mem_oracle, &full_oracle, "after second reopen");
}

#[test]
fn scan_is_memtable_only_and_scan_limit_merges_tables() {
    let dir = Temp::new("merge");
    let mut db = Db::open(&dir.0, SyncPolicy::Never).unwrap();
    let mut mem_oracle = Oracle::default();
    let mut full_oracle = Oracle::default();

    // Persisted table: keys under "p/" plus neighbours.
    for n in 0..10u32 {
        let k = key(b"p/", n);
        let v = value("persisted", n);
        db.put(&k, &v).unwrap();
        mem_oracle.put(&k, &v);
        full_oracle.put(&k, &v);
    }
    for k in [&b"before"[..], &b"q/after"[..]] {
        db.put(k, b"persisted").unwrap();
        mem_oracle.put(k, b"persisted");
        full_oracle.put(k, b"persisted");
    }
    db.flush().unwrap();
    mem_oracle.clear();

    // Memtable-only writes after the flush.
    for n in [2u32, 5, 11, 12] {
        let k = key(b"p/", n);
        let v = value("mem", n);
        db.put(&k, &v).unwrap();
        mem_oracle.put(&k, &v);
        full_oracle.put(&k, &v);
    }
    db.delete(&key(b"p/", 3)).unwrap();
    mem_oracle.delete(&key(b"p/", 3));
    full_oracle.delete(&key(b"p/", 3));
    db.put(b"p/only-mem", b"mem").unwrap();
    mem_oracle.put(b"p/only-mem", b"mem");
    full_oracle.put(b"p/only-mem", b"mem");

    // scan is memtable-only: persisted-only keys must not appear.
    let mem_only = db.scan(b"p/");
    assert_eq!(mem_only, mem_oracle.scan(b"p/"));
    assert!(!mem_only.iter().any(|(k, _)| k == &key(b"p/", 0)));
    assert!(mem_only.iter().any(|(k, _)| k == &key(b"p/", 2)));
    assert!(mem_only.iter().any(|(k, _)| k == b"p/only-mem"));

    // scan_limit merges persisted tables and the memtable, newest wins.
    for limit in [0usize, 1, 3, 5, 20, usize::MAX] {
        assert_eq!(
            db.scan_limit(b"p/", limit).unwrap(),
            full_oracle.scan_limit(b"p/", limit),
            "limit {limit}"
        );
    }
    assert_eq!(
        db.scan_limit(b"", 4).unwrap(),
        full_oracle.scan_limit(b"", 4)
    );
    assert_eq!(db.scan_limit(b"absent", 4).unwrap(), Vec::new());

    // Flush the memtable, reopen, and verify the merged view again.
    db.flush().unwrap();
    mem_oracle.clear();
    db.close().unwrap();
    drop(db);

    let db = Db::open(&dir.0, SyncPolicy::Never).unwrap();
    assert_eq!(db.table_count(), 2);
    assert!(db.scan(b"p/").is_empty(), "scan must stay memtable-only");
    assert_eq!(db.scan(b"p/"), mem_oracle.scan(b"p/"));
    for limit in [0usize, 1, 3, 5, 20, usize::MAX] {
        assert_eq!(
            db.scan_limit(b"p/", limit).unwrap(),
            full_oracle.scan_limit(b"p/", limit),
            "after reopen, limit {limit}"
        );
    }
    assert_eq!(
        db.scan_limit(b"", 4).unwrap(),
        full_oracle.scan_limit(b"", 4)
    );
}

#[test]
fn closed_handle_behavior_is_preserved() {
    let dir = Temp::new("closed");
    let mut db = Db::open(&dir.0, SyncPolicy::Never).unwrap();
    db.put(b"p/1", b"v").unwrap();
    db.flush().unwrap();
    db.put(b"p/2", b"v").unwrap();

    assert_eq!(db.scan(b"p/").len(), 1);
    assert_eq!(db.scan_limit(b"p/", 10).unwrap().len(), 2);

    db.close().unwrap();
    // scan has no Result: it still reports the memtable contents.
    assert_eq!(db.scan(b"p/"), vec![(b"p/2".to_vec(), b"v".to_vec())]);
    // scan_limit reports Closed, as before.
    assert!(matches!(db.scan_limit(b"p/", 10), Err(opdb_core::Error::Closed)));
    assert!(matches!(db.scan_limit(b"", 0), Err(opdb_core::Error::Closed)));
}

#[test]
fn large_memtable_sparse_matches_near_end() {
    let dir = Temp::new("large");
    let mut db = Db::open(&dir.0, SyncPolicy::Never).unwrap();
    let mut oracle = Oracle::default();

    // 20_000 keys spread over the byte space; only a few match the near-end prefix.
    let total = 20_000u32;
    for n in 0..total {
        let mut k = Vec::with_capacity(5);
        k.extend_from_slice(&n.to_be_bytes());
        k.push(0x00);
        let v = value("bulk", n);
        db.put(&k, &v).unwrap();
        oracle.put(&k, &v);
    }
    let near_end = 0xfffe_0000u32;
    for n in 0..5u32 {
        let k = key(&near_end.to_be_bytes(), n);
        let v = value("near-end", n);
        db.put(&k, &v).unwrap();
        oracle.put(&k, &v);
    }
    db.delete(&key(&near_end.to_be_bytes(), 2)).unwrap();
    oracle.delete(&key(&near_end.to_be_bytes(), 2));

    let prefix = near_end.to_be_bytes();
    assert_eq!(db.scan(&prefix), oracle.scan(&prefix));
    assert_eq!(db.scan(&prefix).len(), 4);
    for limit in [0usize, 1, 2, 4, 10] {
        assert_eq!(
            db.scan_limit(&prefix, limit).unwrap(),
            oracle.scan_limit(&prefix, limit)
        );
    }
    // Empty prefix still returns everything in order.
    assert_eq!(db.scan(b""), oracle.scan(b""));
    assert_eq!(db.scan(b""), db.scan_limit(b"", usize::MAX).unwrap());
    // Absent prefix returns nothing.
    assert!(db.scan(b"\xff\xff\xff\xff\xff").is_empty());
    assert!(db.scan_limit(b"\xff\xff\xff\xff\xff", 10).unwrap().is_empty());
}

/// Former implementation: walk the whole memtable and filter by prefix.
fn control_scan(db: &Db, prefix: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    // Rebuild the full ordered view through the public API, then filter.
    db.scan(b"")
        .into_iter()
        .filter(|(k, _)| k.starts_with(prefix))
        .collect()
}

fn median(mut xs: Vec<Duration>) -> Duration {
    xs.sort();
    xs[xs.len() / 2]
}

#[test]
fn measurement_paired_scans_on_identical_large_memtables() {
    let dir = Temp::new("measure");
    let mut db = Db::open(&dir.0, SyncPolicy::Never).unwrap();
    let mut oracle = Oracle::default();

    let total = 50_000u32;
    for n in 0..total {
        let mut k = Vec::with_capacity(5);
        k.extend_from_slice(&n.to_be_bytes());
        k.push(0x00);
        let v = value("bulk", n);
        db.put(&k, &v).unwrap();
        oracle.put(&k, &v);
    }
    let near_end = 0xfffe_0000u32;
    for n in 0..8u32 {
        let k = key(&near_end.to_be_bytes(), n);
        let v = value("near-end", n);
        db.put(&k, &v).unwrap();
        oracle.put(&k, &v);
    }
    db.delete(&key(&near_end.to_be_bytes(), 3)).unwrap();
    oracle.delete(&key(&near_end.to_be_bytes(), 3));

    let key_count = db.scan(b"").len();
    assert_eq!(key_count, oracle.scan(b"").len());
    assert_eq!(key_count, total as usize + 7);

    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty", Vec::new()),
        ("near-end", near_end.to_be_bytes().to_vec()),
        ("absent", b"absent".to_vec()),
        ("0xff", vec![0xff]),
    ];

    for (name, prefix) in &cases {
        let expected = oracle.scan(prefix);
        let mut control_times = Vec::new();
        let mut native_times = Vec::new();
        for _ in 0..30 {
            let start = Instant::now();
            let control = control_scan(&db, prefix);
            control_times.push(start.elapsed());
            assert_eq!(control, expected, "control mismatch for {name}");

            let start = Instant::now();
            let native = db.scan(prefix);
            native_times.push(start.elapsed());
            assert_eq!(native, expected, "native mismatch for {name}");
        }
        let control_median = median(control_times.clone());
        let native_median = median(native_times.clone());
        let control_min = control_times.iter().min().unwrap();
        let control_max = control_times.iter().max().unwrap();
        let native_min = native_times.iter().min().unwrap();
        let native_max = native_times.iter().max().unwrap();
        println!(
            "TASK-132 measurement prefix={name} keys={key_count} matches={} control_raw_ns={:?} control_median_ns={} control_spread_ns={}..{} native_raw_ns={:?} native_median_ns={} native_spread_ns={}..{}",
            expected.len(),
            control_times.iter().map(|d| d.as_nanos()).collect::<Vec<_>>(),
            control_median.as_nanos(),
            control_min.as_nanos(),
            control_max.as_nanos(),
            native_times.iter().map(|d| d.as_nanos()).collect::<Vec<_>>(),
            native_median.as_nanos(),
            native_min.as_nanos(),
            native_max.as_nanos(),
        );
    }
}

#[test]
fn write_batch_applies_puts_and_deletes_in_order() {
    let dir = Temp::new("batch");
    let mut db = Db::open(&dir.0, SyncPolicy::Never).unwrap();
    let mut oracle = Oracle::default();
    let ops = vec![
        Op::Put(b"p/1".to_vec(), b"one".to_vec()),
        Op::Put(b"p/2".to_vec(), b"two".to_vec()),
        Op::Delete(b"p/1".to_vec()),
        Op::Put(b"p/3".to_vec(), b"three".to_vec()),
        Op::Delete(b"p/3".to_vec()),
        Op::Put(b"p/3".to_vec(), b"three-again".to_vec()),
    ];
    db.write_batch(&ops).unwrap();
    for op in &ops {
        match op {
            Op::Put(k, v) => oracle.put(k, v),
            Op::Delete(k) => oracle.delete(k),
        }
    }
    assert_eq!(db.scan(b"p/"), oracle.scan(b"p/"));
    assert_eq!(db.scan_limit(b"p/", 10).unwrap(), oracle.scan_limit(b"p/", 10));
}
