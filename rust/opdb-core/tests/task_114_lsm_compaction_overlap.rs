//! TASK-114: compaction across overlapping table generations.
//!
//! Builds many overlapping SSTables (including tombstone-only ranges and keys
//! resurrected after deletion), compacts them, and compares point reads, prefix
//! scans and reopen against an independent `BTreeMap` oracle after every
//! generation. Also checks that obsolete table files are removed and that
//! deleted keys are never resurrected.

use opdb_core::lsm::db::Db;
use opdb_core::lsm::SyncPolicy;
use opdb_core::Op;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

/// Temporary database directory removed on drop.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "opdb-task114-{tag}-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Independent oracle: the expected live key/value state.
#[derive(Default)]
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
}

/// Every key the workload ever touches, so reads cover live, deleted and
/// never-written keys.
fn probe_keys() -> Vec<Vec<u8>> {
    let mut keys = Vec::new();
    for i in 0u16..48 {
        keys.push(format!("k{i:03}").into_bytes());
    }
    for i in 0u16..16 {
        keys.push(format!("p{i:02}").into_bytes());
    }
    for i in 0u16..8 {
        keys.push(format!("z{i:02}").into_bytes());
    }
    keys.push(b"absent-key".to_vec());
    keys.push(b"".to_vec());
    keys
}

fn prefixes() -> Vec<Vec<u8>> {
    vec![
        b"".to_vec(),
        b"k".to_vec(),
        b"k0".to_vec(),
        b"k01".to_vec(),
        b"p".to_vec(),
        b"p0".to_vec(),
        b"z".to_vec(),
        b"zz".to_vec(),
        b"absent".to_vec(),
    ]
}

/// Compares point reads, prefix scans and limited scans against the oracle.
fn assert_matches_oracle(db: &Db, oracle: &Oracle, context: &str) {
    for key in probe_keys() {
        let expected = oracle.get(&key);
        let actual = db
            .try_get(&key)
            .unwrap_or_else(|e| panic!("{context}: try_get({key:?}) failed: {e:?}"));
        assert_eq!(actual, expected, "{context}: point read mismatch for {key:?}");
    }
    for prefix in prefixes() {
        let expected = oracle.scan(&prefix);
        let actual = db
            .scan_all(&prefix)
            .unwrap_or_else(|e| panic!("{context}: scan_all({prefix:?}) failed: {e:?}"));
        assert_eq!(actual, expected, "{context}: scan_all mismatch for prefix {prefix:?}");

        for limit in [0usize, 1, 3, 7, expected.len(), expected.len() + 5] {
            let expected_limited: Vec<(Vec<u8>, Vec<u8>)> =
                expected.iter().take(limit).cloned().collect();
            let actual_limited = db
                .scan_limit(&prefix, limit)
                .unwrap_or_else(|e| panic!("{context}: scan_limit({prefix:?}, {limit}) failed: {e:?}"));
            assert_eq!(
                actual_limited, expected_limited,
                "{context}: scan_limit mismatch for prefix {prefix:?} limit {limit}"
            );
        }
    }
}

/// Names of `sst-*.sst` files currently present in the directory.
fn sst_files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("read db dir")
        .map(|entry| entry.expect("dir entry").file_name())
        .filter_map(|name| name.to_str().map(|s| s.to_owned()))
        .filter(|name| name.starts_with("sst-") && name.ends_with(".sst"))
        .collect();
    names.sort();
    names
}

/// Closes the handle (releasing the exclusive directory lock), reopens the
/// database, checks it against the oracle, and returns the new handle.
fn reopen_and_check(db: Db, dir: &Path, oracle: &Oracle, context: &str) -> Db {
    let mut db = db;
    db.close()
        .unwrap_or_else(|e| panic!("{context}: close before reopen failed: {e:?}"));
    drop(db);
    let db = Db::open(dir, SyncPolicy::EveryBatch)
        .unwrap_or_else(|e| panic!("{context}: reopen failed: {e:?}"));
    assert_eq!(db.torn_tail(), None, "{context}: unexpected torn WAL tail");
    assert_matches_oracle(&db, oracle, context);
    db
}

/// Flushes one generation of overlapping writes, then checks reads and reopen.
fn flush_generation(
    db: &mut Db,
    oracle: &mut Oracle,
    dir: &Path,
    generation: usize,
    ops: &[Op],
) {
    db.write_batch(ops)
        .unwrap_or_else(|e| panic!("generation {generation}: write_batch failed: {e:?}"));
    for op in ops {
        match op {
            Op::Put(k, v) => oracle.put(k, v),
            Op::Delete(k) => oracle.delete(k),
        }
    }
    db.flush()
        .unwrap_or_else(|e| panic!("generation {generation}: flush failed: {e:?}"));
    assert_matches_oracle(db, oracle, &format!("generation {generation} after flush"));

    // Release the exclusive directory lock before reopening the same directory.
    // `Db::open` takes the lock, so it must not run while the old handle is live.
    db.close()
        .unwrap_or_else(|e| panic!("generation {generation}: close before reopen failed: {e:?}"));
    let reopened = Db::open(dir, SyncPolicy::EveryBatch)
        .unwrap_or_else(|e| panic!("generation {generation}: reopen failed: {e:?}"));
    assert_eq!(
        reopened.torn_tail(),
        None,
        "generation {generation}: unexpected torn WAL tail"
    );
    assert_matches_oracle(
        &reopened,
        oracle,
        &format!("generation {generation} after reopen"),
    );
    *db = reopened;
}

fn put(key: &str, value: &str) -> Op {
    Op::Put(key.as_bytes().to_vec(), value.as_bytes().to_vec())
}

fn del(key: &str) -> Op {
    Op::Delete(key.as_bytes().to_vec())
}

/// Builds a workload of overlapping generations:
/// - every generation rewrites a shared hot range with new values,
/// - some generations delete keys that older generations wrote,
/// - some generations resurrect previously deleted keys,
/// - one generation is tombstone-only (a pure deletion range),
/// - one generation writes only keys that are later deleted everywhere.
fn generation_ops(generation: usize) -> Vec<Op> {
    let mut ops = Vec::new();
    match generation {
        0 => {
            // Base generation: wide spread of keys.
            for i in 0u16..48 {
                ops.push(put(&format!("k{i:03}"), &format!("gen0-v{i}")));
            }
            for i in 0u16..16 {
                ops.push(put(&format!("p{i:02}"), &format!("gen0-p{i}")));
            }
            for i in 0u16..8 {
                ops.push(put(&format!("z{i:02}"), &format!("gen0-z{i}")));
            }
        }
        1 => {
            // Overlap: rewrite part of the hot range, delete a slice.
            for i in 0u16..24 {
                ops.push(put(&format!("k{i:03}"), &format!("gen1-v{i}")));
            }
            for i in 4u16..12 {
                ops.push(del(&format!("k{i:03}")));
            }
            for i in 0u16..8 {
                ops.push(put(&format!("p{i:02}"), &format!("gen1-p{i}")));
            }
        }
        2 => {
            // Tombstone-only generation: deletes only, no puts at all.
            for i in 12u16..20 {
                ops.push(del(&format!("k{i:03}")));
            }
            for i in 8u16..16 {
                ops.push(del(&format!("p{i:02}")));
            }
            for i in 0u16..4 {
                ops.push(del(&format!("z{i:02}")));
            }
        }
        3 => {
            // Resurrection: keys deleted in generations 1 and 2 come back.
            for i in 4u16..12 {
                ops.push(put(&format!("k{i:03}"), &format!("gen3-resurrect-v{i}")));
            }
            for i in 12u16..16 {
                ops.push(put(&format!("k{i:03}"), &format!("gen3-resurrect-v{i}")));
            }
            for i in 0u16..4 {
                ops.push(put(&format!("z{i:02}"), &format!("gen3-resurrect-z{i}")));
            }
        }
        4 => {
            // Overlap again: rewrite the resurrected range and delete a new slice.
            for i in 8u16..20 {
                ops.push(put(&format!("k{i:03}"), &format!("gen4-v{i}")));
            }
            for i in 16u16..24 {
                ops.push(del(&format!("k{i:03}")));
            }
            for i in 4u16..8 {
                ops.push(put(&format!("p{i:02}"), &format!("gen4-p{i}")));
            }
        }
        5 => {
            // Keys written only to be deleted later; plus a resurrection of k016.
            for i in 40u16..48 {
                ops.push(put(&format!("k{i:03}"), &format!("gen5-v{i}")));
            }
            ops.push(put("k016", "gen5-resurrect-v016"));
            ops.push(put("z07", "gen5-resurrect-z07"));
        }
        6 => {
            // Delete the generation-5-only keys and the resurrected ones.
            for i in 40u16..48 {
                ops.push(del(&format!("k{i:03}")));
            }
            ops.push(del("k016"));
            ops.push(del("z07"));
            for i in 0u16..8 {
                ops.push(put(&format!("k{i:03}"), &format!("gen6-v{i}")));
            }
        }
        7 => {
            // Final overlapping generation: mixed puts and deletes across ranges.
            for i in 0u16..48 {
                if i % 3 == 0 {
                    ops.push(del(&format!("k{i:03}")));
                } else {
                    ops.push(put(&format!("k{i:03}"), &format!("gen7-v{i}")));
                }
            }
            for i in 0u16..16 {
                if i % 2 == 0 {
                    ops.push(put(&format!("p{i:02}"), &format!("gen7-p{i}")));
                } else {
                    ops.push(del(&format!("p{i:02}")));
                }
            }
            for i in 0u16..8 {
                ops.push(put(&format!("z{i:02}"), &format!("gen7-z{i}")));
            }
        }
        _ => unreachable!("generation out of range"),
    }
    ops
}

#[test]
fn compaction_across_overlapping_generations_matches_oracle() {
    let dir = TempDir::new("overlap");
    let mut oracle = Oracle::default();
    let mut db = Db::open(dir.path(), SyncPolicy::EveryBatch).expect("open db");

    let generations = 8usize;
    for generation in 0..generations {
        let ops = generation_ops(generation);
        flush_generation(&mut db, &mut oracle, dir.path(), generation, &ops);
    }

    // Many overlapping tables must exist before compaction.
    assert_eq!(
        db.table_count(),
        generations,
        "expected one live table per generation before compaction"
    );
    let before_files = sst_files(dir.path());
    assert_eq!(
        before_files.len(),
        generations,
        "expected one SST file per generation before compaction, found {before_files:?}"
    );
    assert_matches_oracle(&db, &oracle, "before compaction");

    // Compact everything into a single table.
    db.compact().expect("compact");
    assert_eq!(db.table_count(), 1, "compaction must leave exactly one table");
    assert_matches_oracle(&db, &oracle, "after compaction");

    // Obsolete tables must be gone; only the compacted table remains.
    let after_files = sst_files(dir.path());
    assert_eq!(
        after_files.len(),
        1,
        "obsolete SST files must be removed, found {after_files:?}"
    );
    for old in &before_files {
        assert!(
            !after_files.contains(old),
            "obsolete table {old} still present after compaction"
        );
    }

    // Deleted keys must not be resurrected by compaction.
    for key in probe_keys() {
        let expected = oracle.get(&key);
        let actual = db.try_get(&key).expect("try_get after compaction");
        assert_eq!(actual, expected, "post-compaction read mismatch for {key:?}");
    }

    // Reopen after compaction and re-check everything.
    let mut db = reopen_and_check(db, dir.path(), &oracle, "after compaction reopen");
    assert_eq!(db.table_count(), 1, "reopen must see the single compacted table");
    assert_eq!(
        sst_files(dir.path()),
        after_files,
        "reopen must not recreate obsolete tables"
    );

    // A further generation after compaction still matches the oracle.
    let ops = vec![
        put("k000", "post-compaction-v0"),
        del("k001"),
        put("k002", "post-compaction-v2"),
        del("p00"),
        put("z00", "post-compaction-z0"),
    ];
    db.write_batch(&ops).expect("post-compaction write_batch");
    for op in &ops {
        match op {
            Op::Put(k, v) => oracle.put(k, v),
            Op::Delete(k) => oracle.delete(k),
        }
    }
    db.flush().expect("post-compaction flush");
    assert_matches_oracle(&db, &oracle, "after post-compaction flush");
    assert_eq!(db.table_count(), 2, "expected two tables after post-compaction flush");

    db.compact().expect("second compact");
    assert_eq!(db.table_count(), 1, "second compaction must leave one table");
    assert_matches_oracle(&db, &oracle, "after second compaction");
    assert_eq!(
        sst_files(dir.path()).len(),
        1,
        "second compaction must remove obsolete tables"
    );

    let mut db = reopen_and_check(db, dir.path(), &oracle, "after second compaction reopen");
    assert_eq!(db.table_count(), 1);
    db.close().expect("close");
}

#[test]
fn tombstone_only_generations_do_not_resurrect_deleted_keys() {
    let dir = TempDir::new("tombstones");
    let mut oracle = Oracle::default();
    let mut db = Db::open(dir.path(), SyncPolicy::EveryBatch).expect("open db");

    // Generation 0: write a range of keys.
    let mut ops = Vec::new();
    for i in 0u16..32 {
        ops.push(put(&format!("t{i:03}"), &format!("v{i}")));
    }
    db.write_batch(&ops).expect("write gen0");
    for op in &ops {
        if let Op::Put(k, v) = op {
            oracle.put(k, v);
        }
    }
    db.flush().expect("flush gen0");
    assert_matches_oracle(&db, &oracle, "gen0");

    // Generation 1: tombstone-only table deleting the whole range.
    let mut ops = Vec::new();
    for i in 0u16..32 {
        ops.push(del(&format!("t{i:03}")));
    }
    db.write_batch(&ops).expect("write gen1");
    for op in &ops {
        if let Op::Delete(k) = op {
            oracle.delete(k);
        }
    }
    db.flush().expect("flush gen1");
    assert_matches_oracle(&db, &oracle, "gen1 tombstone-only");

    // Generation 2: another tombstone-only table over a sub-range.
    let mut ops = Vec::new();
    for i in 8u16..24 {
        ops.push(del(&format!("t{i:03}")));
    }
    db.write_batch(&ops).expect("write gen2");
    for op in &ops {
        if let Op::Delete(k) = op {
            oracle.delete(k);
        }
    }
    db.flush().expect("flush gen2");
    assert_matches_oracle(&db, &oracle, "gen2 tombstone-only");

    assert_eq!(db.table_count(), 3, "expected three tables before compaction");
    let before_files = sst_files(dir.path());
    assert_eq!(before_files.len(), 3);

    // Compact: all keys are deleted, so the merged table set becomes empty.
    db.compact().expect("compact tombstone-only");
    assert_eq!(db.table_count(), 0, "all-deleted compaction must leave no tables");
    assert_matches_oracle(&db, &oracle, "after tombstone compaction");
    assert!(
        sst_files(dir.path()).is_empty(),
        "obsolete tables must be removed, found {:?}",
        sst_files(dir.path())
    );

    // Reopen: deleted keys must stay deleted.
    let mut db = reopen_and_check(db, dir.path(), &oracle, "tombstone reopen");
    assert_eq!(db.table_count(), 0);
    for i in 0u16..32 {
        let key = format!("t{i:03}").into_bytes();
        assert_eq!(
            db.try_get(&key).expect("try_get deleted key"),
            None,
            "deleted key {key:?} was resurrected"
        );
    }

    // Writing a new key after the empty compaction still works.
    db.put(b"fresh", b"value").expect("put fresh");
    oracle.put(b"fresh", b"value");
    db.flush().expect("flush fresh");
    assert_matches_oracle(&db, &oracle, "after fresh write");
    let mut db = reopen_and_check(db, dir.path(), &oracle, "fresh reopen");
    assert_eq!(db.table_count(), 1);
    db.close().expect("close");
}

#[test]
fn resurrected_keys_survive_compaction_and_reopen() {
    let dir = TempDir::new("resurrect");
    let mut oracle = Oracle::default();
    let mut db = Db::open(dir.path(), SyncPolicy::EveryBatch).expect("open db");

    // Gen 0: write keys.
    let mut ops = Vec::new();
    for i in 0u16..16 {
        ops.push(put(&format!("r{i:03}"), &format!("old{i}")));
    }
    db.write_batch(&ops).expect("write gen0");
    for op in &ops {
        if let Op::Put(k, v) = op {
            oracle.put(k, v);
        }
    }
    db.flush().expect("flush gen0");

    // Gen 1: delete half.
    let mut ops = Vec::new();
    for i in 0u16..16 {
        if i % 2 == 0 {
            ops.push(del(&format!("r{i:03}")));
        }
    }
    db.write_batch(&ops).expect("write gen1");
    for op in &ops {
        if let Op::Delete(k) = op {
            oracle.delete(k);
        }
    }
    db.flush().expect("flush gen1");
    assert_matches_oracle(&db, &oracle, "gen1");

    // Gen 2: resurrect some deleted keys with new values.
    let mut ops = Vec::new();
    for i in 0u16..16 {
        if i % 4 == 0 {
            ops.push(put(&format!("r{i:03}"), &format!("resurrected{i}")));
        }
    }
    db.write_batch(&ops).expect("write gen2");
    for op in &ops {
        if let Op::Put(k, v) = op {
            oracle.put(k, v);
        }
    }
    db.flush().expect("flush gen2");
    assert_matches_oracle(&db, &oracle, "gen2");

    // Gen 3: delete a resurrected key again.
    let mut ops = Vec::new();
    ops.push(del("r000"));
    ops.push(del("r008"));
    db.write_batch(&ops).expect("write gen3");
    for op in &ops {
        if let Op::Delete(k) = op {
            oracle.delete(k);
        }
    }
    db.flush().expect("flush gen3");
    assert_matches_oracle(&db, &oracle, "gen3");

    assert_eq!(db.table_count(), 4);
    let before_files = sst_files(dir.path());
    assert_eq!(before_files.len(), 4);

    db.compact().expect("compact");
    assert_eq!(db.table_count(), 1);
    assert_matches_oracle(&db, &oracle, "after compaction");
    let after_files = sst_files(dir.path());
    assert_eq!(after_files.len(), 1, "found {after_files:?}");
    for old in &before_files {
        assert!(!after_files.contains(old), "obsolete table {old} still present");
    }

    // Explicitly check resurrected and re-deleted keys.
    assert_eq!(
        db.try_get(b"r004").expect("try_get r004"),
        Some(b"resurrected4".to_vec())
    );
    assert_eq!(db.try_get(b"r000").expect("try_get r000"), None);
    assert_eq!(db.try_get(b"r008").expect("try_get r008"), None);
    assert_eq!(db.try_get(b"r002").expect("try_get r002"), None);

    let mut db = reopen_and_check(db, dir.path(), &oracle, "resurrect reopen");
    assert_eq!(db.table_count(), 1);
    assert_eq!(
        db.try_get(b"r004").expect("try_get r004 after reopen"),
        Some(b"resurrected4".to_vec())
    );
    assert_eq!(db.try_get(b"r000").expect("try_get r000 after reopen"), None);
    db.close().expect("close");
}
