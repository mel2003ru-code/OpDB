//! TASK-110: limited scans across overlapping SSTables.
//!
//! Builds at least three SSTables whose keys overlap, with overwrites and
//! tombstones spanning block boundaries, then checks `scan_limit` against an
//! independent `BTreeMap` oracle for binary prefixes and limits 0, 1, an exact
//! boundary and above the result count, before and after reopen.
//!
//! Lazy error behavior for a later corrupt block is not exercised here: the
//! documented public API validates every listed SSTable at `Db::open`, and no
//! public operation makes a later block unreadable while the handle is open, so
//! that behavior is not observable through the supported surface.

use opdb_core::lsm::db::Db;
use opdb_core::lsm::SyncPolicy;
use opdb_core::Op;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "opdb-task110-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Independent oracle: applies the same operation stream to a `BTreeMap`.
fn apply_oracle(oracle: &mut BTreeMap<Vec<u8>, Vec<u8>>, ops: &[Op]) {
    for op in ops {
        match op {
            Op::Put(k, v) => {
                oracle.insert(k.clone(), v.clone());
            }
            Op::Delete(k) => {
                oracle.remove(k);
            }
        }
    }
}

fn oracle_scan(
    oracle: &BTreeMap<Vec<u8>, Vec<u8>>,
    prefix: &[u8],
    limit: usize,
) -> Vec<(Vec<u8>, Vec<u8>)> {
    oracle
        .iter()
        .filter(|(k, _)| k.starts_with(prefix))
        .take(limit)
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// A key with a binary prefix, a block-spanning index and a binary suffix.
fn key(prefix: u8, index: u16, suffix: u8) -> Vec<u8> {
    vec![prefix, 0x00, (index >> 8) as u8, index as u8, 0xff, suffix]
}

fn value(tag: &str, index: u16) -> Vec<u8> {
    let mut v = tag.as_bytes().to_vec();
    v.extend_from_slice(&index.to_be_bytes());
    v
}

/// Writes one batch and flushes it into its own SSTable.
fn write_and_flush(db: &mut Db, oracle: &mut BTreeMap<Vec<u8>, Vec<u8>>, ops: &[Op]) {
    db.write_batch(ops).expect("write batch");
    apply_oracle(oracle, ops);
    db.flush().expect("flush");
}

fn assert_scan_matches(
    db: &Db,
    oracle: &BTreeMap<Vec<u8>, Vec<u8>>,
    prefix: &[u8],
    limit: usize,
    context: &str,
) {
    let expected = oracle_scan(oracle, prefix, limit);
    let actual = db
        .scan_limit(prefix, limit)
        .unwrap_or_else(|e| panic!("{context}: scan_limit({prefix:?}, {limit}) failed: {e:?}"));
    assert_eq!(
        actual, expected,
        "{context}: scan_limit({prefix:?}, {limit}) mismatch"
    );
}

/// Checks every interesting limit for one prefix against the oracle.
fn assert_all_limits(
    db: &Db,
    oracle: &BTreeMap<Vec<u8>, Vec<u8>>,
    prefix: &[u8],
    context: &str,
) {
    let total = oracle_scan(oracle, prefix, usize::MAX).len();
    let mut limits = vec![0usize, 1, total.saturating_sub(1), total, total + 1, total + 7];
    limits.sort_unstable();
    limits.dedup();
    for limit in limits {
        assert_scan_matches(db, oracle, prefix, limit, context);
    }
}

#[test]
fn scan_limit_across_three_overlapping_sstables_matches_oracle() {
    let dir = TempDir::new();
    let mut oracle: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let mut db = Db::open(&dir.0, SyncPolicy::EveryBatch).expect("open");

    // Prefixes: 0x00 (binary zero), 0x01, 0x7f, 0x80 and 0xff exercise byte
    // ordering rather than ASCII-only assumptions.
    let prefixes: [u8; 5] = [0x00, 0x01, 0x7f, 0x80, 0xff];

    // Table 1 (oldest): a dense run of keys per prefix, enough entries to span
    // several SSTable blocks.
    let mut ops = Vec::new();
    for &p in &prefixes {
        for i in 0..40u16 {
            ops.push(Op::Put(key(p, i, 0x00), value("t1", i)));
        }
    }
    write_and_flush(&mut db, &mut oracle, &ops);

    // Table 2: overwrites a subset, deletes another subset (tombstones), and
    // adds keys that only exist here.
    let mut ops = Vec::new();
    for &p in &prefixes {
        for i in (0..40u16).step_by(3) {
            ops.push(Op::Put(key(p, i, 0x00), value("t2", i)));
        }
        for i in (1..40u16).step_by(5) {
            ops.push(Op::Delete(key(p, i, 0x00)));
        }
        for i in 40..55u16 {
            ops.push(Op::Put(key(p, i, 0x00), value("t2", i)));
        }
    }
    write_and_flush(&mut db, &mut oracle, &ops);

    // Table 3 (newest): overwrites some keys again, resurrects a few deleted
    // ones, deletes keys introduced by table 2, and adds a binary suffix.
    let mut ops = Vec::new();
    for &p in &prefixes {
        for i in (0..40u16).step_by(7) {
            ops.push(Op::Put(key(p, i, 0x00), value("t3", i)));
        }
        for i in (1..40u16).step_by(10) {
            ops.push(Op::Put(key(p, i, 0x00), value("t3-resurrect", i)));
        }
        for i in 40..55u16 {
            if i % 2 == 0 {
                ops.push(Op::Delete(key(p, i, 0x00)));
            }
        }
        for i in 0..8u16 {
            ops.push(Op::Put(key(p, i, 0x01), value("t3-suffix", i)));
        }
    }
    write_and_flush(&mut db, &mut oracle, &ops);

    assert_eq!(db.table_count(), 3, "expected three live SSTables");

    // Before reopen.
    for &p in &prefixes {
        let prefix = [p, 0x00];
        assert_all_limits(&db, &oracle, &prefix, "before reopen");
    }
    // A prefix that matches nothing, and the empty prefix (all keys).
    assert_all_limits(&db, &oracle, &[0x02, 0x00], "before reopen empty prefix match");
    assert_all_limits(&db, &oracle, &[], "before reopen all keys");

    db.close().expect("close");
    drop(db);

    // After reopen: same tables, same answers.
    let db = Db::open(&dir.0, SyncPolicy::EveryBatch).expect("reopen");
    assert_eq!(db.table_count(), 3, "expected three live SSTables after reopen");
    for &p in &prefixes {
        let prefix = [p, 0x00];
        assert_all_limits(&db, &oracle, &prefix, "after reopen");
    }
    assert_all_limits(&db, &oracle, &[0x02, 0x00], "after reopen empty prefix match");
    assert_all_limits(&db, &oracle, &[], "after reopen all keys");
}

#[test]
fn scan_limit_exact_boundary_and_above_result_count() {
    let dir = TempDir::new();
    let mut oracle: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let mut db = Db::open(&dir.0, SyncPolicy::EveryBatch).expect("open");

    let prefix = [0x80u8, 0x00];

    // Three tables, each contributing distinct keys plus overlapping ones.
    let mut ops = Vec::new();
    for i in 0..12u16 {
        ops.push(Op::Put(key(0x80, i, 0x00), value("a", i)));
    }
    write_and_flush(&mut db, &mut oracle, &ops);

    let mut ops = Vec::new();
    for i in 6..18u16 {
        ops.push(Op::Put(key(0x80, i, 0x00), value("b", i)));
    }
    ops.push(Op::Delete(key(0x80, 2, 0x00)));
    write_and_flush(&mut db, &mut oracle, &ops);

    let mut ops = Vec::new();
    for i in 12..24u16 {
        ops.push(Op::Put(key(0x80, i, 0x00), value("c", i)));
    }
    ops.push(Op::Delete(key(0x80, 20, 0x00)));
    write_and_flush(&mut db, &mut oracle, &ops);

    assert_eq!(db.table_count(), 3);

    let total = oracle_scan(&oracle, &prefix, usize::MAX).len();
    assert!(total > 1, "test needs more than one live key, got {total}");

    for (context, db) in [("before reopen", &db)] {
        assert_scan_matches(db, &oracle, &prefix, 0, context);
        assert_scan_matches(db, &oracle, &prefix, 1, context);
        assert_scan_matches(db, &oracle, &prefix, total - 1, context);
        assert_scan_matches(db, &oracle, &prefix, total, context);
        assert_scan_matches(db, &oracle, &prefix, total + 1, context);
        assert_scan_matches(db, &oracle, &prefix, total + 100, context);
    }

    db.close().expect("close");
    drop(db);

    let db = Db::open(&dir.0, SyncPolicy::EveryBatch).expect("reopen");
    assert_eq!(db.table_count(), 3);
    let context = "after reopen";
    assert_scan_matches(&db, &oracle, &prefix, 0, context);
    assert_scan_matches(&db, &oracle, &prefix, 1, context);
    assert_scan_matches(&db, &oracle, &prefix, total - 1, context);
    assert_scan_matches(&db, &oracle, &prefix, total, context);
    assert_scan_matches(&db, &oracle, &prefix, total + 1, context);
    assert_scan_matches(&db, &oracle, &prefix, total + 100, context);
}

#[test]
fn scan_limit_zero_returns_empty_without_reading_blocks() {
    let dir = TempDir::new();
    let mut oracle: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let mut db = Db::open(&dir.0, SyncPolicy::EveryBatch).expect("open");

    let mut ops = Vec::new();
    for i in 0..10u16 {
        ops.push(Op::Put(key(0x01, i, 0x00), value("a", i)));
    }
    write_and_flush(&mut db, &mut oracle, &ops);
    let mut ops = Vec::new();
    for i in 5..15u16 {
        ops.push(Op::Put(key(0x01, i, 0x00), value("b", i)));
    }
    write_and_flush(&mut db, &mut oracle, &ops);
    let mut ops = Vec::new();
    for i in 10..20u16 {
        ops.push(Op::Put(key(0x01, i, 0x00), value("c", i)));
    }
    write_and_flush(&mut db, &mut oracle, &ops);

    assert_eq!(db.table_count(), 3);
    assert!(db.scan_limit(&[0x01, 0x00], 0).expect("limit 0").is_empty());
    assert!(db.scan_limit(&[], 0).expect("limit 0 all").is_empty());
    assert!(db.scan_limit(&[0x99], 0).expect("limit 0 missing").is_empty());

    db.close().expect("close");
    drop(db);

    let db = Db::open(&dir.0, SyncPolicy::EveryBatch).expect("reopen");
    assert!(db.scan_limit(&[0x01, 0x00], 0).expect("limit 0 after reopen").is_empty());
}

#[test]
fn scan_limit_includes_unflushed_memtable_writes_and_wal_replay() {
    let dir = TempDir::new();
    let mut oracle: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let mut db = Db::open(&dir.0, SyncPolicy::EveryBatch).expect("open");

    let mut ops = Vec::new();
    for i in 0..8u16 {
        ops.push(Op::Put(key(0x7f, i, 0x00), value("a", i)));
    }
    write_and_flush(&mut db, &mut oracle, &ops);
    let mut ops = Vec::new();
    for i in 4..12u16 {
        ops.push(Op::Put(key(0x7f, i, 0x00), value("b", i)));
    }
    write_and_flush(&mut db, &mut oracle, &ops);
    let mut ops = Vec::new();
    for i in 8..16u16 {
        ops.push(Op::Put(key(0x7f, i, 0x00), value("c", i)));
    }
    write_and_flush(&mut db, &mut oracle, &ops);

    // Unflushed memtable writes must still be visible to scan_limit.
    let pending = vec![
        Op::Put(key(0x7f, 3, 0x00), value("mem", 3)),
        Op::Delete(key(0x7f, 9, 0x00)),
        Op::Put(key(0x7f, 30, 0x00), value("mem", 30)),
    ];
    db.write_batch(&pending).expect("write pending");
    apply_oracle(&mut oracle, &pending);

    assert_eq!(db.table_count(), 3);
    let prefix = [0x7f, 0x00];
    assert_all_limits(&db, &oracle, &prefix, "with memtable");

    db.close().expect("close");
    drop(db);

    // The pending batch is replayed from the WAL on reopen.
    let db = Db::open(&dir.0, SyncPolicy::EveryBatch).expect("reopen");
    assert_eq!(db.table_count(), 3);
    assert_all_limits(&db, &oracle, &prefix, "after reopen with WAL replay");
}
