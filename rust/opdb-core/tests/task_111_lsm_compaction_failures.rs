//! TASK-111: compaction crash boundaries with a live WAL.
//!
//! Exercises `CrashPoint` values that `compact()` actually invokes
//! (`AfterSstWritten`, `AfterManifestWritten`, `AfterOldFilesDeleted`) after
//! several flushed generations plus acknowledged unflushed mixed writes.
//! Every reopen is compared against an independent `BTreeMap` oracle for
//! point reads, full scans and limited scans, and subsequent writes and
//! tombstones are checked.
//!
//! These are simulated process interruptions: the handle is closed and the
//! directory is reopened in the same process. They do not establish
//! power-loss guarantees.

use opdb_core::lsm::db::{CrashPoint, Db};
use opdb_core::lsm::SyncPolicy;
use opdb_core::{Op, Result};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "opdb-task111-{tag}-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Independent oracle: the live key/value view of every acknowledged write.
#[derive(Default)]
struct Oracle {
    map: BTreeMap<Vec<u8>, Vec<u8>>,
}

impl Oracle {
    fn apply(&mut self, ops: &[Op]) {
        for op in ops {
            match op {
                Op::Put(k, v) => {
                    self.map.insert(k.clone(), v.clone());
                }
                Op::Delete(k) => {
                    self.map.remove(k);
                }
            }
        }
    }

    fn put(&mut self, key: &[u8], value: &[u8]) {
        self.apply(&[Op::Put(key.to_vec(), value.to_vec())]);
    }

    fn delete(&mut self, key: &[u8]) {
        self.apply(&[Op::Delete(key.to_vec())]);
    }

    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.map.get(key).cloned()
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

/// Keys used by the workload; includes keys that are later tombstoned.
const KEYS: &[&[u8]] = &[
    b"a/1", b"a/2", b"a/3", b"b/1", b"b/2", b"c/1", b"c/2", b"d/1", b"e/1", b"f/1",
];

const PREFIXES: &[&[u8]] = &[b"", b"a/", b"b/", b"c/", b"z/"];

/// Compares point reads, full scans and limited scans against the oracle.
fn assert_matches_oracle(db: &Db, oracle: &Oracle, context: &str) {
    for key in KEYS {
        assert_eq!(
            db.try_get(key).expect("try_get"),
            oracle.get(key),
            "{context}: point read of {:?}",
            String::from_utf8_lossy(key)
        );
    }
    // A key that was never written must stay absent.
    assert_eq!(db.try_get(b"never/written").expect("try_get"), None, "{context}: absent key");

    for prefix in PREFIXES {
        let expected = oracle.scan(prefix);
        assert_eq!(
            db.scan_all(prefix).expect("scan_all"),
            expected,
            "{context}: scan_all prefix {:?}",
            String::from_utf8_lossy(prefix)
        );
        for limit in [0usize, 1, 2, 3, 5, 100] {
            assert_eq!(
                db.scan_limit(prefix, limit).expect("scan_limit"),
                oracle.scan_limit(prefix, limit),
                "{context}: scan_limit prefix {:?} limit {limit}",
                String::from_utf8_lossy(prefix)
            );
        }
    }
}

/// Builds several flushed generations plus acknowledged unflushed mixed writes.
/// Returns the oracle for everything acknowledged so far.
fn build_workload(db: &mut Db) -> Oracle {
    let mut oracle = Oracle::default();

    // Generation 1: initial values for every key.
    for (i, key) in KEYS.iter().enumerate() {
        let value = format!("gen1-value-{i}");
        db.put(key, value.as_bytes()).expect("put gen1");
        oracle.put(key, value.as_bytes());
    }
    db.flush().expect("flush gen1");

    // Generation 2: overwrites and tombstones.
    let batch2: Vec<Op> = vec![
        Op::Put(b"a/1".to_vec(), b"gen2-a1".to_vec()),
        Op::Put(b"a/2".to_vec(), b"gen2-a2".to_vec()),
        Op::Delete(b"b/1".to_vec()),
        Op::Put(b"c/1".to_vec(), b"gen2-c1".to_vec()),
        Op::Delete(b"d/1".to_vec()),
        Op::Put(b"e/1".to_vec(), b"gen2-e1".to_vec()),
    ];
    db.write_batch(&batch2).expect("write batch gen2");
    oracle.apply(&batch2);
    db.flush().expect("flush gen2");

    // Generation 3: more overwrites, a resurrection of a tombstoned key, new tombstones.
    let batch3: Vec<Op> = vec![
        Op::Put(b"a/3".to_vec(), b"gen3-a3".to_vec()),
        Op::Delete(b"a/2".to_vec()),
        Op::Put(b"b/1".to_vec(), b"gen3-b1-resurrected".to_vec()),
        Op::Put(b"c/2".to_vec(), b"gen3-c2".to_vec()),
        Op::Delete(b"e/1".to_vec()),
        Op::Put(b"f/1".to_vec(), b"gen3-f1".to_vec()),
    ];
    db.write_batch(&batch3).expect("write batch gen3");
    oracle.apply(&batch3);
    db.flush().expect("flush gen3");

    // Acknowledged unflushed mixed writes living only in the live WAL.
    let live_batch: Vec<Op> = vec![
        Op::Put(b"a/1".to_vec(), b"wal-a1".to_vec()),
        Op::Delete(b"a/3".to_vec()),
        Op::Put(b"b/2".to_vec(), b"wal-b2".to_vec()),
        Op::Delete(b"c/1".to_vec()),
        Op::Put(b"d/1".to_vec(), b"wal-d1-resurrected".to_vec()),
        Op::Put(b"e/1".to_vec(), b"wal-e1-resurrected".to_vec()),
        Op::Delete(b"f/1".to_vec()),
    ];
    db.write_batch(&live_batch).expect("write live batch");
    oracle.apply(&live_batch);

    oracle
}

/// Runs the full scenario for one crash point.
fn run_crash_point(point: CrashPoint) {
    let dir = TempDir::new("compaction");
    let policy = SyncPolicy::EveryBatch;

    let mut db = Db::open(dir.path(), policy).expect("open fresh db");
    let mut oracle = build_workload(&mut db);
    assert_eq!(db.table_count(), 3, "three flushed generations before compaction");
    assert_matches_oracle(&db, &oracle, "before compaction");

    // The crash point fires inside compact(), after the merged table is written.
    db.set_crash_point(Some(point));
    let result = db.compact();
    assert!(
        matches!(result, Err(opdb_core::Error::Closed)),
        "{point:?}: compact must stop at the crash point, got {result:?}"
    );
    // The interrupted handle is closed and refuses further work.
    assert!(
        matches!(db.put(b"after/crash", b"rejected"), Err(opdb_core::Error::Closed)),
        "{point:?}: writes rejected after interruption"
    );
    assert!(
        matches!(db.compact(), Err(opdb_core::Error::Closed)),
        "{point:?}: compact rejected after interruption"
    );
    drop(db);

    // First reopen: the acknowledged state must be fully visible, including the live WAL.
    let mut db = Db::open(dir.path(), policy).expect("first reopen");
    assert_eq!(db.torn_tail(), None, "{point:?}: no torn WAL tail expected");
    assert_matches_oracle(&db, &oracle, &format!("{point:?} first reopen"));

    // Subsequent writes and tombstones after recovery.
    let after_batch: Vec<Op> = vec![
        Op::Put(b"a/2".to_vec(), b"after-a2".to_vec()),
        Op::Delete(b"b/1".to_vec()),
        Op::Put(b"g/1".to_vec(), b"after-g1".to_vec()),
        Op::Delete(b"d/1".to_vec()),
    ];
    db.write_batch(&after_batch).expect("write after recovery");
    oracle.apply(&after_batch);
    assert_matches_oracle(&db, &oracle, &format!("{point:?} after recovery writes"));

    // Flush the recovered writes so the second reopen also exercises tables.
    db.flush().expect("flush after recovery");
    assert_matches_oracle(&db, &oracle, &format!("{point:?} after recovery flush"));

    // One more acknowledged unflushed write before the second reopen.
    db.put(b"h/1", b"second-reopen-wal").expect("put before second reopen");
    oracle.put(b"h/1", b"second-reopen-wal");
    db.close().expect("close before second reopen");
    drop(db);

    // Second reopen: everything must still match the oracle.
    let mut db = Db::open(dir.path(), policy).expect("second reopen");
    assert_eq!(db.torn_tail(), None, "{point:?}: no torn WAL tail on second reopen");
    assert_matches_oracle(&db, &oracle, &format!("{point:?} second reopen"));

    // Final writes and tombstones after the second reopen, then a third reopen to confirm durability.
    let final_batch: Vec<Op> = vec![
        Op::Put(b"c/1".to_vec(), b"final-c1".to_vec()),
        Op::Delete(b"a/1".to_vec()),
        Op::Delete(b"g/1".to_vec()),
        Op::Put(b"i/1".to_vec(), b"final-i1".to_vec()),
    ];
    db.write_batch(&final_batch).expect("final write batch");
    oracle.apply(&final_batch);
    assert_matches_oracle(&db, &oracle, &format!("{point:?} after final writes"));
    db.close().expect("final close");
    drop(db);

    let db = Db::open(dir.path(), policy).expect("third reopen");
    assert_eq!(db.torn_tail(), None, "{point:?}: no torn WAL tail on third reopen");
    assert_matches_oracle(&db, &oracle, &format!("{point:?} third reopen"));
}

#[test]
fn compaction_crash_after_sst_written_preserves_live_wal() {
    run_crash_point(CrashPoint::AfterSstWritten);
}

#[test]
fn compaction_crash_after_manifest_written_preserves_live_wal() {
    run_crash_point(CrashPoint::AfterManifestWritten);
}

#[test]
fn compaction_crash_after_old_files_deleted_preserves_live_wal() {
    run_crash_point(CrashPoint::AfterOldFilesDeleted);
}

/// Compaction that completes normally must also keep the live WAL and match the oracle.
#[test]
fn compaction_without_crash_preserves_live_wal() {
    let dir = TempDir::new("compaction-ok");
    let policy = SyncPolicy::EveryBatch;

    let mut db = Db::open(dir.path(), policy).expect("open fresh db");
    let mut oracle = build_workload(&mut db);
    assert_eq!(db.table_count(), 3);

    db.compact().expect("compact");
    assert_eq!(db.table_count(), 1, "compaction merges every table into one");
    assert_matches_oracle(&db, &oracle, "after compaction");

    // The live WAL must still be replayed after reopen.
    db.close().expect("close");
    drop(db);
    let mut db = Db::open(dir.path(), policy).expect("reopen after compaction");
    assert_eq!(db.torn_tail(), None);
    assert_matches_oracle(&db, &oracle, "reopen after compaction");

    db.put(b"a/1", b"post-compaction").expect("put after compaction");
    oracle.put(b"a/1", b"post-compaction");
    db.delete(b"b/2").expect("delete after compaction");
    oracle.delete(b"b/2");
    assert_matches_oracle(&db, &oracle, "writes after compaction");
    db.close().expect("close");
    drop(db);

    let db = Db::open(dir.path(), policy).expect("second reopen after compaction");
    assert_matches_oracle(&db, &oracle, "second reopen after compaction");
}

/// Compaction triggered automatically at the end of a flush must also keep the live WAL.
#[test]
fn automatic_compaction_trigger_preserves_live_wal() {
    let dir = TempDir::new("auto-compaction");
    let policy = SyncPolicy::EveryBatch;

    let mut db = Db::open(dir.path(), policy).expect("open fresh db");
    db.set_compaction_trigger(Some(2));
    let mut oracle = Oracle::default();

    for round in 0..3u32 {
        let key = format!("auto/{round}");
        let value = format!("value-{round}");
        db.put(key.as_bytes(), value.as_bytes()).expect("put");
        oracle.put(key.as_bytes(), value.as_bytes());
        db.flush().expect("flush");
        assert_eq!(db.table_count(), 1, "trigger keeps a single merged table");
    }

    // Acknowledged unflushed write after the automatic compaction.
    db.put(b"auto/live", b"in-wal").expect("put live");
    oracle.put(b"auto/live", b"in-wal");
    db.delete(b"auto/0").expect("delete auto/0");
    oracle.delete(b"auto/0");
    assert_matches_oracle(&db, &oracle, "after automatic compaction");
    db.close().expect("close");
    drop(db);

    let db = Db::open(dir.path(), policy).expect("reopen");
    assert_eq!(db.torn_tail(), None);
    assert_matches_oracle(&db, &oracle, "reopen after automatic compaction");
}

/// A compaction that drops every entry (all tombstones) must not resurrect data from the live WAL.
#[test]
fn empty_compaction_result_preserves_live_wal() {
    let dir = TempDir::new("empty-compaction");
    let policy = SyncPolicy::EveryBatch;

    let mut db = Db::open(dir.path(), policy).expect("open fresh db");
    let mut oracle = Oracle::default();

    db.put(b"gone/1", b"first").expect("put");
    oracle.put(b"gone/1", b"first");
    db.flush().expect("flush 1");

    db.delete(b"gone/1").expect("delete");
    oracle.delete(b"gone/1");
    db.flush().expect("flush 2");

    // Live WAL write that must survive the empty compaction.
    db.put(b"live/1", b"wal value").expect("put live");
    oracle.put(b"live/1", b"wal value");

    db.compact().expect("compact to empty");
    assert_eq!(db.table_count(), 0, "all tombstones dropped");
    assert_matches_oracle(&db, &oracle, "after empty compaction");
    db.close().expect("close");
    drop(db);

    let mut db = Db::open(dir.path(), policy).expect("reopen");
    assert_eq!(db.torn_tail(), None);
    assert_matches_oracle(&db, &oracle, "reopen after empty compaction");

    db.put(b"later/1", b"after").expect("put later");
    oracle.put(b"later/1", b"after");
    assert_matches_oracle(&db, &oracle, "writes after empty compaction");
    db.close().expect("close");
    drop(db);

    let db = Db::open(dir.path(), policy).expect("second reopen");
    assert_matches_oracle(&db, &oracle, "second reopen after empty compaction");
}

/// Sanity check that the crash point is consumed by the interrupted compaction and
/// that a later compaction on a fresh handle still works.
#[test]
fn crash_point_is_consumed_and_later_compaction_succeeds() -> Result<()> {
    let dir = TempDir::new("crash-then-compact");
    let policy = SyncPolicy::EveryBatch;

    let mut db = Db::open(dir.path(), policy)?;
    let mut oracle = build_workload(&mut db);
    db.set_crash_point(Some(CrashPoint::AfterManifestWritten));
    assert!(matches!(db.compact(), Err(opdb_core::Error::Closed)));
    drop(db);

    let mut db = Db::open(dir.path(), policy)?;
    assert_matches_oracle(&db, &oracle, "after crash");
    // The crash point was consumed by the interrupted handle; a new handle has none set.
    db.compact()?;
    assert_eq!(db.table_count(), 1);
    assert_matches_oracle(&db, &oracle, "after later compaction");

    db.put(b"a/1", b"final")?;
    oracle.put(b"a/1", b"final");
    db.close()?;
    drop(db);

    let db = Db::open(dir.path(), policy)?;
    assert_matches_oracle(&db, &oracle, "reopen after later compaction");
    Ok(())
}
