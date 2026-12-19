//! TASK-125: opening an LSM with a missing or invalid-header manifest-listed SST must fail closed.
//!
//! The manifest is the single source of truth for live tables. When a listed table cannot be opened,
//! `Db::open` must return an error *before* deleting or modifying any recovery file: orphan temporary
//! files, unlisted table files and the live WAL must all survive byte-for-byte. After the listed table
//! is restored, reopening must succeed, report the orphans it removed, and serve reads that match an
//! independent `BTreeMap` oracle.

use opdb_core::lsm::db::Db;
use opdb_core::lsm::SyncPolicy;
use opdb_core::{Error, Op};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

/// Self-cleaning temporary directory (std only, no external crates).
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "opdb-task125-{tag}-{}-{}",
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

/// Snapshot of every regular file in `dir`: name -> exact bytes.
fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    for entry in fs::read_dir(dir).expect("read dir") {
        let entry = entry.expect("dir entry");
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if path.is_file() {
            out.insert(name, fs::read(&path).expect("read file"));
        }
    }
    out
}

/// Builds a database with one flushed table plus a live WAL segment, and returns the oracle.
fn build_fixture(dir: &Path) -> BTreeMap<Vec<u8>, Vec<u8>> {
    let mut oracle: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let mut db = Db::open(dir, SyncPolicy::EveryBatch).expect("open fresh db");

    // Flushed table (sst-00000001.sst) from wal-00000001.log.
    for i in 0..8u8 {
        let key = format!("flushed-{i:02}").into_bytes();
        let value = format!("value-{i:02}").into_bytes();
        db.put(&key, &value).expect("put flushed");
        oracle.insert(key, value);
    }
    db.flush().expect("flush");
    assert_eq!(db.table_count(), 1, "fixture must have exactly one listed table");

    // Live WAL segment (wal-00000002.log) that is newer than the last flush.
    for i in 0..4u8 {
        let key = format!("wal-{i:02}").into_bytes();
        let value = format!("wal-value-{i:02}").into_bytes();
        db.put(&key, &value).expect("put wal");
        oracle.insert(key, value);
    }
    // Overwrite one flushed key in the WAL so the newest source wins.
    let key = b"flushed-03".to_vec();
    let value = b"overwritten-in-wal".to_vec();
    db.put(&key, &value).expect("put overwrite");
    oracle.insert(key, value);

    db.close().expect("close fixture");
    drop(db);
    oracle
}

/// Adds recovery files that a crashed flush could have left behind.
fn add_orphans(dir: &Path) {
    // Orphan temporary files (leftovers of an interrupted SSTable write).
    fs::write(dir.join("sst-00000009.sst.tmp"), b"orphan temp sst bytes")
        .expect("write orphan tmp sst");
    fs::write(dir.join("MANIFEST.tmp"), b"orphan temp manifest bytes")
        .expect("write orphan tmp manifest");
    // Unlisted table file: looks like a real SSTable but the manifest does not reference it.
    fs::write(dir.join("sst-00000007.sst"), b"unlisted table bytes")
        .expect("write unlisted sst");
}

const LISTED_TABLE: &str = "sst-00000001.sst";
const LIVE_WAL: &str = "wal-00000002.log";
const ORPHANS: [&str; 3] = ["sst-00000009.sst.tmp", "MANIFEST.tmp", "sst-00000007.sst"];

/// Runs the full fail-closed scenario for one kind of damage to the listed table.
fn fail_closed_scenario(tag: &str, damage: impl Fn(&Path)) {
    let tmp = TempDir::new(tag);
    let dir = tmp.path();
    let oracle = build_fixture(dir);
    add_orphans(dir);

    let listed_path = dir.join(LISTED_TABLE);
    let saved_listed = fs::read(&listed_path).expect("read listed table");
    assert!(!saved_listed.is_empty(), "listed table must not be empty");

    // Sanity: the fixture opens cleanly and matches the oracle before damage.
    {
        let mut db = Db::open(dir, SyncPolicy::EveryBatch).expect("open healthy fixture");
        assert_eq!(db.table_count(), 1);
        for (k, v) in &oracle {
            assert_eq!(db.try_get(k).expect("get"), Some(v.clone()));
        }
        assert_eq!(db.try_get(b"absent").expect("get absent"), None);
        db.close().expect("close healthy");
    }

    // Re-add orphans that the healthy open above legitimately cleaned up.
    add_orphans(dir);

    // Damage the manifest-listed table.
    damage(&listed_path);

    let before = snapshot(dir);
    assert!(before.contains_key(LIVE_WAL), "live WAL must exist before open");
    for name in ORPHANS {
        assert!(before.contains_key(name), "orphan {name} must exist before open");
    }

    // Open must fail: the listed table is missing or has an invalid header.
    let open_result = Db::open(dir, SyncPolicy::EveryBatch);
    assert!(
        open_result.is_err(),
        "open must fail closed when the listed table is missing or invalid"
    );
    drop(open_result);

    // No recovery file may be deleted or modified by the failed open.
    let after = snapshot(dir);
    assert_eq!(
        after, before,
        "failed open must not delete or modify any recovery file"
    );
    for name in ORPHANS {
        assert!(after.contains_key(name), "orphan {name} must survive failed open");
    }
    assert!(after.contains_key(LIVE_WAL), "live WAL must survive failed open");

    // Restore the listed table and reopen.
    fs::write(&listed_path, &saved_listed).expect("restore listed table");
    let mut db = Db::open(dir, SyncPolicy::EveryBatch).expect("reopen after restore");

    // Orphan reporting: exactly the leftover files, sorted, and they are gone from disk.
    let mut expected_orphans: Vec<String> = ORPHANS.iter().map(|s| s.to_string()).collect();
    expected_orphans.sort();
    assert_eq!(
        db.recovered_orphans(),
        expected_orphans,
        "reopen must report the removed orphan files"
    );
    for name in ORPHANS {
        assert!(
            !dir.join(name).exists(),
            "orphan {name} must be removed after a successful open"
        );
    }
    assert!(dir.join(LISTED_TABLE).exists(), "listed table must remain");
    assert!(dir.join(LIVE_WAL).exists(), "live WAL must remain");
    assert_eq!(db.table_count(), 1);

    // Independent BTreeMap oracle: every key, plus an absent key.
    for (k, v) in &oracle {
        assert_eq!(
            db.try_get(k).expect("get after reopen"),
            Some(v.clone()),
            "value mismatch for key {:?}",
            String::from_utf8_lossy(k)
        );
    }
    assert_eq!(db.try_get(b"absent").expect("get absent"), None);

    // Full scan must equal the oracle exactly (byte order, no tombstones).
    let scanned = db.scan_all(b"").expect("scan_all");
    let expected: Vec<(Vec<u8>, Vec<u8>)> = oracle
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    assert_eq!(scanned, expected, "scan_all must match the BTreeMap oracle");

    // The database must still be writable after recovery.
    db.write_batch(&[Op::Put(b"post-recovery".to_vec(), b"ok".to_vec())])
        .expect("write after recovery");
    assert_eq!(
        db.try_get(b"post-recovery").expect("get post-recovery"),
        Some(b"ok".to_vec())
    );
    db.close().expect("close after recovery");
    drop(db);

    // Reopen once more: the post-recovery write must be durable.
    let mut db = Db::open(dir, SyncPolicy::EveryBatch).expect("final reopen");
    assert_eq!(
        db.try_get(b"post-recovery").expect("get post-recovery"),
        Some(b"ok".to_vec())
    );
    for (k, v) in &oracle {
        assert_eq!(db.try_get(k).expect("get final"), Some(v.clone()));
    }
    db.close().expect("close final");
}

#[test]
fn missing_listed_table_fails_closed_and_preserves_recovery_files() {
    fail_closed_scenario("missing", |listed| {
        fs::remove_file(listed).expect("remove listed table");
    });
}

#[test]
fn invalid_header_listed_table_fails_closed_and_preserves_recovery_files() {
    fail_closed_scenario("bad-header", |listed| {
        // Same length as a real table, but the footer magic is wrong: SsTable::open
        // rejects it with Error::BadMagic before any cleanup can run.
        let len = fs::metadata(listed).expect("metadata").len() as usize;
        assert!(len >= 36, "listed table must have a footer");
        let mut bytes = vec![b'X'; len];
        // Keep the file non-empty and clearly not a valid SSTable.
        bytes[0] = b'!';
        fs::write(listed, &bytes).expect("write invalid header table");
    });
}

#[test]
fn truncated_listed_table_fails_closed_and_preserves_recovery_files() {
    fail_closed_scenario("truncated", |listed| {
        // Shorter than the 36-byte footer: SsTable::open reports Error::Corrupt.
        fs::write(listed, b"short").expect("truncate listed table");
    });
}

#[test]
fn failed_open_error_is_not_a_silent_empty_database() {
    let tmp = TempDir::new("error-kind");
    let dir = tmp.path();
    let _oracle = build_fixture(dir);
    let listed = dir.join(LISTED_TABLE);
    fs::remove_file(&listed).expect("remove listed table");

    let err = Db::open(dir, SyncPolicy::EveryBatch)
        .err()
        .expect("open must fail when the listed table is missing");
    // A missing listed table surfaces as an I/O error, never as a successful empty open.
    assert!(
        matches!(err, Error::Io(_)),
        "expected an I/O error for a missing listed table, got {err:?}"
    );
    assert!(!listed.exists(), "failed open must not recreate the listed table");
}
