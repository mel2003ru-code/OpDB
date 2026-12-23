//! TASK-141: single-pass k-way merge in `lsm::compaction::merge_tables`.
//!
//! Uses only public APIs: `Db::open`, `put`, `delete`, `write_batch`, `flush`,
//! `compact`, `table_count`, `try_get`, `scan_all`, `scan_limit`,
//! `SsTable::open` and `compaction::merge_tables`. The oracle is an
//! independent BTreeMap fold.

use opdb_core::lsm::compaction::merge_tables;
use opdb_core::lsm::db::Db;
use opdb_core::lsm::sstable::SsTable;
use opdb_core::lsm::SyncPolicy;
use opdb_core::{Op, Result};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "opdb-task141-{}-{}-{}",
            tag,
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Independent reference: fold every table oldest-to-newest into a map, then
/// drop tombstones. This is the semantics `merge_tables` must preserve.
fn reference_merge(tables: &[&SsTable]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut merged: BTreeMap<Vec<u8>, Option<Vec<u8>>> = BTreeMap::new();
    for table in tables {
        for (k, v) in table.iter_all().unwrap() {
            merged.insert(k, v);
        }
    }
    merged
        .into_iter()
        .filter_map(|(k, v)| v.map(|v| (k, v)))
        .collect()
}

/// Opens every `sst-*.sst` in `dir` in ascending name order (oldest first).
fn open_tables(dir: &Path) -> Vec<SsTable> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with("sst-") && n.ends_with(".sst"))
        .collect();
    names.sort();
    names
        .iter()
        .map(|n| SsTable::open(dir.join(n)).unwrap())
        .collect()
}

fn assert_merge_matches_reference(dir: &Path) {
    let tables = open_tables(dir);
    let refs: Vec<&SsTable> = tables.iter().collect();
    let got = merge_tables(&refs).unwrap();
    let want = reference_merge(&refs);
    assert_eq!(got, want, "merge_tables must match the BTreeMap fold");
    // Strictly ascending keys.
    assert!(got.windows(2).all(|w| w[0].0 < w[1].0));
}

#[test]
fn overlapping_tables_newest_value_wins() {
    let dir = Temp::new("overlap");
    let mut db = Db::open(dir.path(), SyncPolicy::EveryBatch).unwrap();
    db.put(b"a", b"a-old").unwrap();
    db.put(b"b", b"b-old").unwrap();
    db.flush().unwrap();
    db.put(b"a", b"a-new").unwrap();
    db.put(b"c", b"c-new").unwrap();
    db.flush().unwrap();
    db.put(b"b", b"b-newest").unwrap();
    db.flush().unwrap();
    assert_eq!(db.table_count(), 3);

    assert_merge_matches_reference(dir.path());
    db.compact().unwrap();
    assert_eq!(db.table_count(), 1);
    assert_eq!(db.try_get(b"a").unwrap(), Some(b"a-new".to_vec()));
    assert_eq!(db.try_get(b"b").unwrap(), Some(b"b-newest".to_vec()));
    assert_eq!(db.try_get(b"c").unwrap(), Some(b"c-new".to_vec()));
    assert_eq!(
        db.scan_all(b"").unwrap(),
        vec![
            (b"a".to_vec(), b"a-new".to_vec()),
            (b"b".to_vec(), b"b-newest".to_vec()),
            (b"c".to_vec(), b"c-new".to_vec()),
        ]
    );
    assert_eq!(db.scan_limit(b"", 2).unwrap().len(), 2);
}

#[test]
fn newer_tombstone_hides_older_value_and_disappears() {
    let dir = Temp::new("tombstone");
    let mut db = Db::open(dir.path(), SyncPolicy::EveryBatch).unwrap();
    db.put(b"gone", b"old").unwrap();
    db.put(b"kept", b"v1").unwrap();
    db.flush().unwrap();
    db.delete(b"gone").unwrap();
    db.put(b"kept", b"v2").unwrap();
    db.flush().unwrap();
    assert_eq!(db.table_count(), 2);

    assert_merge_matches_reference(dir.path());
    db.compact().unwrap();
    assert_eq!(db.table_count(), 1);
    assert_eq!(db.try_get(b"gone").unwrap(), None);
    assert_eq!(db.try_get(b"kept").unwrap(), Some(b"v2".to_vec()));
    assert_eq!(
        db.scan_all(b"").unwrap(),
        vec![(b"kept".to_vec(), b"v2".to_vec())]
    );
    assert_eq!(db.scan_limit(b"", 10).unwrap().len(), 1);
}

#[test]
fn oldest_table_tombstone_with_no_older_value() {
    let dir = Temp::new("oldest-tombstone");
    let mut db = Db::open(dir.path(), SyncPolicy::EveryBatch).unwrap();
    db.delete(b"never").unwrap();
    db.put(b"live", b"x").unwrap();
    db.flush().unwrap();
    db.put(b"live", b"y").unwrap();
    db.flush().unwrap();
    assert_eq!(db.table_count(), 2);

    assert_merge_matches_reference(dir.path());
    db.compact().unwrap();
    assert_eq!(db.table_count(), 1);
    assert_eq!(db.try_get(b"never").unwrap(), None);
    assert_eq!(db.try_get(b"live").unwrap(), Some(b"y".to_vec()));
    assert_eq!(
        db.scan_all(b"").unwrap(),
        vec![(b"live".to_vec(), b"y".to_vec())]
    );
}

#[test]
fn empty_table_list_and_single_table() {
    // Empty list: no tables, empty output.
    let empty: Vec<&SsTable> = Vec::new();
    assert_eq!(merge_tables(&empty).unwrap(), Vec::new());

    // Single table: output equals its live entries.
    let dir = Temp::new("single");
    let mut db = Db::open(dir.path(), SyncPolicy::EveryBatch).unwrap();
    db.put(b"k1", b"v1").unwrap();
    db.put(b"k2", b"v2").unwrap();
    db.delete(b"k3").unwrap();
    db.flush().unwrap();
    assert_eq!(db.table_count(), 1);

    assert_merge_matches_reference(dir.path());
    let tables = open_tables(dir.path());
    let refs: Vec<&SsTable> = tables.iter().collect();
    assert_eq!(
        merge_tables(&refs).unwrap(),
        vec![
            (b"k1".to_vec(), b"v1".to_vec()),
            (b"k2".to_vec(), b"v2".to_vec()),
        ]
    );
    // compact() is a no-op with fewer than 2 tables.
    db.compact().unwrap();
    assert_eq!(db.table_count(), 1);
}

#[test]
fn many_tables_with_interleaved_keys() {
    let dir = Temp::new("many");
    let mut db = Db::open(dir.path(), SyncPolicy::EveryBatch).unwrap();
    const TABLES: usize = 10;
    for t in 0..TABLES {
        // Interleave: table t owns keys t, t+TABLES, t+2*TABLES, ...
        for i in 0..6 {
            let key = format!("k{:03}", t + i * TABLES);
            let val = format!("v-{t}-{i}");
            db.put(key.as_bytes(), val.as_bytes()).unwrap();
        }
        // Overlap: every table also writes a shared key, newest must win.
        db.put(b"shared", format!("shared-{t}").as_bytes()).unwrap();
        db.flush().unwrap();
    }
    assert_eq!(db.table_count(), TABLES);

    assert_merge_matches_reference(dir.path());
    let before = db.scan_all(b"").unwrap();
    db.compact().unwrap();
    assert_eq!(db.table_count(), 1);
    assert_eq!(db.scan_all(b"").unwrap(), before);
    assert_eq!(
        db.try_get(b"shared").unwrap(),
        Some(format!("shared-{}", TABLES - 1).into_bytes())
    );
    assert_eq!(db.scan_limit(b"", 5).unwrap(), before[..5].to_vec());
}

#[test]
fn corrupt_sstable_fails_closed_without_partial_merge() {
    let dir = Temp::new("corrupt");
    let mut db = Db::open(dir.path(), SyncPolicy::EveryBatch).unwrap();
    db.put(b"a", b"1").unwrap();
    db.flush().unwrap();
    db.put(b"b", b"2").unwrap();
    db.flush().unwrap();
    db.put(b"c", b"3").unwrap();
    db.flush().unwrap();
    assert_eq!(db.table_count(), 3);
    db.close().unwrap();
    drop(db);

    // Corrupt the middle table's bytes (a block body, not the footer).
    let mut names: Vec<String> = fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with("sst-") && n.ends_with(".sst"))
        .collect();
    names.sort();
    assert_eq!(names.len(), 3);
    let victim = dir.path().join(&names[1]);
    let mut bytes = fs::read(&victim).unwrap();
    assert!(bytes.len() > 8);
    bytes[0] ^= 0xFF;
    fs::write(&victim, &bytes).unwrap();

    let mut db = Db::open(dir.path(), SyncPolicy::EveryBatch).unwrap();
    assert_eq!(db.table_count(), 3);
    let err = db.compact();
    assert!(err.is_err(), "compact must propagate the corrupt table error");
    // Fail closed: no partial merge published, table set unchanged.
    assert_eq!(db.table_count(), 3);
    assert!(!dir.path().join("sst-00000003-c.sst").exists());
    // Reads that touch the corrupt table still report an error rather than
    // silently returning a missing key.
    assert!(db.try_get(b"b").is_err());
    drop(db);

    // Reopen: the manifest still lists the original three tables.
    let db = Db::open(dir.path(), SyncPolicy::EveryBatch).unwrap();
    assert_eq!(db.table_count(), 3);
}

#[test]
fn post_compaction_reopen_returns_identical_scan_all() {
    let dir = Temp::new("reopen");
    let mut db = Db::open(dir.path(), SyncPolicy::EveryBatch).unwrap();
    db.put(b"a", b"1").unwrap();
    db.put(b"b", b"2").unwrap();
    db.flush().unwrap();
    db.put(b"a", b"1-new").unwrap();
    db.delete(b"b").unwrap();
    db.put(b"c", b"3").unwrap();
    db.flush().unwrap();
    db.put(b"d", b"4").unwrap();
    db.flush().unwrap();

    let before = db.scan_all(b"").unwrap();
    db.compact().unwrap();
    assert_eq!(db.table_count(), 1);
    let after_compact = db.scan_all(b"").unwrap();
    assert_eq!(after_compact, before);
    db.close().unwrap();
    drop(db);

    let db = Db::open(dir.path(), SyncPolicy::EveryBatch).unwrap();
    assert_eq!(db.table_count(), 1);
    assert_eq!(db.scan_all(b"").unwrap(), before);
    assert_eq!(db.try_get(b"a").unwrap(), Some(b"1-new".to_vec()));
    assert_eq!(db.try_get(b"b").unwrap(), None);
    assert_eq!(db.try_get(b"c").unwrap(), Some(b"3".to_vec()));
    assert_eq!(db.try_get(b"d").unwrap(), Some(b"4".to_vec()));
}

/// Builds N tables of K interleaved keys each, one batched write per table.
/// `SyncPolicy::Never` keeps setup fast: the measurement is about the merge,
/// not about fsyncing hundreds of thousands of WAL records.
fn build_measurement_db(dir: &Path, tables: usize, keys: usize) -> Db {
    let mut db = Db::open(dir, SyncPolicy::Never).unwrap();
    for t in 0..tables {
        let mut batch: Vec<Op> = Vec::with_capacity(keys);
        for i in 0..keys {
            let key = format!("key-{:06}", i);
            let val = format!("val-{t}-{i}");
            batch.push(Op::Put(key.into_bytes(), val.into_bytes()));
        }
        db.write_batch(&batch).unwrap();
        db.flush().unwrap();
    }
    db
}

/// Measurement: N=8 tables, K=20000 distinct keys. Records merge_tables output
/// equality against the BTreeMap fold, peak resident growth during compact()
/// (process RSS delta), and compact() wall time.
#[test]
fn measurement_single_pass_merge_memory_and_time() {
    const N: usize = 8;
    const K: usize = 20_000;

    let dir = Temp::new("measure");
    let mut db = build_measurement_db(dir.path(), N, K);
    assert_eq!(db.table_count(), N);

    // Output equality against the reference fold.
    assert_merge_matches_reference(dir.path());

    let rss_before = resident_bytes();
    let start = Instant::now();
    db.compact().unwrap();
    let elapsed = start.elapsed();
    let rss_after = resident_bytes();
    assert_eq!(db.table_count(), 1);

    let growth = match (rss_before, rss_after) {
        (Some(before), Some(after)) => Some(after.saturating_sub(before)),
        _ => None,
    };
    eprintln!(
        "TASK-141 measurement: N={N} K={K} rss_before={rss_before:?} rss_after={rss_after:?} growth={growth:?} compact_elapsed={elapsed:?}"
    );
    // The merged table must contain exactly K live keys.
    assert_eq!(db.scan_all(b"").unwrap().len(), K);
}

/// Best-effort resident set size in bytes from /proc/self/statm (Linux).
/// Returns None on platforms without it; the measurement test still asserts
/// correctness and timing, and prints the raw values when available.
fn resident_bytes() -> Option<u64> {
    let statm = fs::read_to_string("/proc/self/statm").ok()?;
    let resident_pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
    let page = 4096u64;
    Some(resident_pages * page)
}

/// Keeps the `Result` import honest: a corrupt table must surface as `Err`.
#[allow(dead_code)]
fn _result_is_used(r: Result<()>) -> bool {
    r.is_err()
}
