//! TASK-127: a corrupt LSM MANIFEST must fail closed.
//!
//! A complete manifest is damaged after flushed tables and live WAL writes exist,
//! with orphan temporary files and unlisted SST files present. `Db::open` must
//! fail without changing any recovery file. After restoring the manifest, open
//! must report the orphans in sorted order and reads must match an independent
//! `BTreeMap` oracle across reopen.

use opdb_core::lsm::db::Db;
use opdb_core::lsm::SyncPolicy;
use opdb_core::Error;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "opdb-task127-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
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

/// Snapshot of every regular file in the directory: name -> bytes.
fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    for item in fs::read_dir(dir).expect("read dir") {
        let item = item.expect("dir entry");
        let name = item.file_name().to_string_lossy().into_owned();
        let meta = item.metadata().expect("metadata");
        assert!(meta.is_file(), "unexpected non-file entry {name}");
        out.insert(name, fs::read(item.path()).expect("read file"));
    }
    out
}

/// Independent oracle: apply a put/delete to a plain map.
fn oracle_put(map: &mut BTreeMap<Vec<u8>, Vec<u8>>, key: &[u8], value: &[u8]) {
    map.insert(key.to_vec(), value.to_vec());
}

fn oracle_delete(map: &mut BTreeMap<Vec<u8>, Vec<u8>>, key: &[u8]) {
    map.remove(key);
}

/// Compare every oracle key plus a few absent keys against the database.
fn assert_matches_oracle(db: &Db, oracle: &BTreeMap<Vec<u8>, Vec<u8>>) {
    for (key, value) in oracle {
        assert_eq!(
            db.try_get(key).expect("try_get"),
            Some(value.clone()),
            "value mismatch for key {:?}",
            String::from_utf8_lossy(key)
        );
    }
    for absent in [b"absent-a".as_slice(), b"absent-b", b"zzz-never-written"] {
        assert_eq!(db.try_get(absent).expect("try_get absent"), None);
    }
}

#[test]
fn corrupt_manifest_fails_closed_and_preserves_recovery_files() {
    let dir = TempDir::new();
    let mut oracle: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();

    // Build flushed tables plus live WAL writes.
    {
        let mut db = Db::open(dir.path(), SyncPolicy::EveryBatch).expect("open");
        for i in 0..8u32 {
            let key = format!("flush-a-{i:02}");
            let value = format!("value-a-{i:02}");
            db.put(key.as_bytes(), value.as_bytes()).expect("put");
            oracle_put(&mut oracle, key.as_bytes(), value.as_bytes());
        }
        db.flush().expect("flush 1");

        for i in 0..8u32 {
            let key = format!("flush-b-{i:02}");
            let value = format!("value-b-{i:02}");
            db.put(key.as_bytes(), value.as_bytes()).expect("put");
            oracle_put(&mut oracle, key.as_bytes(), value.as_bytes());
        }
        // Overwrite and delete keys that live in the first table.
        db.put(b"flush-a-00", b"overwritten").expect("put");
        oracle_put(&mut oracle, b"flush-a-00", b"overwritten");
        db.delete(b"flush-a-01").expect("delete");
        oracle_delete(&mut oracle, b"flush-a-01");
        db.flush().expect("flush 2");

        // Live WAL writes that are not flushed yet.
        for i in 0..6u32 {
            let key = format!("wal-{i:02}");
            let value = format!("wal-value-{i:02}");
            db.put(key.as_bytes(), value.as_bytes()).expect("put");
            oracle_put(&mut oracle, key.as_bytes(), value.as_bytes());
        }
        db.put(b"flush-b-03", b"wal-overwrite").expect("put");
        oracle_put(&mut oracle, b"flush-b-03", b"wal-overwrite");
        db.delete(b"flush-b-04").expect("delete");
        oracle_delete(&mut oracle, b"flush-b-04");
        db.close().expect("close");
    }

    // The manifest must be complete and list the flushed tables.
    let manifest_path = dir.path().join("MANIFEST");
    let manifest_bytes = fs::read(&manifest_path).expect("read manifest");
    assert!(manifest_bytes.len() > 16, "manifest should be complete");
    assert_eq!(&manifest_bytes[..8], b"OPDBMAN\0");

    // Orphan temporary files and unlisted SST files left by a crashed flush.
    let orphan_tmp = "MANIFEST.tmp";
    let orphan_sst = "sst-00000099.sst";
    fs::write(dir.path().join(orphan_tmp), b"orphan temp bytes").expect("write tmp");
    fs::write(dir.path().join(orphan_sst), b"orphan sst bytes").expect("write sst");

    // Corrupt the complete manifest: flip a byte inside the CRC-protected body.
    let mut corrupt = manifest_bytes.clone();
    let flip_at = corrupt.len() - 6;
    corrupt[flip_at] ^= 0xff;
    assert_ne!(corrupt, manifest_bytes);
    fs::write(&manifest_path, &corrupt).expect("write corrupt manifest");

    let before = snapshot(dir.path());
    assert!(before.contains_key(orphan_tmp));
    assert!(before.contains_key(orphan_sst));
    assert!(before.contains_key("MANIFEST"));

    // Open must fail and must not change any recovery file.
    let failed = Db::open(dir.path(), SyncPolicy::EveryBatch);
    assert!(
        matches!(failed, Err(Error::Corrupt { .. }) | Err(Error::BadMagic)),
        "expected manifest corruption error, got {:?}",
        failed.err()
    );
    let after = snapshot(dir.path());
    assert_eq!(before, after, "failed open changed recovery files");

    // Restore the manifest and reopen.
    fs::write(&manifest_path, &manifest_bytes).expect("restore manifest");
    let mut db = Db::open(dir.path(), SyncPolicy::EveryBatch).expect("reopen after restore");

    // Orphans are reported in sorted order.
    let mut expected_orphans = vec![orphan_sst.to_owned(), orphan_tmp.to_owned()];
    expected_orphans.sort();
    assert_eq!(db.recovered_orphans(), expected_orphans);
    assert!(!dir.path().join(orphan_tmp).exists());
    assert!(!dir.path().join(orphan_sst).exists());

    // Reads match the independent oracle across tables and the live WAL.
    assert_eq!(db.table_count(), 2);
    assert_matches_oracle(&db, &oracle);

    // A second reopen must still match the oracle.
    db.close().expect("close");
    drop(db);
    let db = Db::open(dir.path(), SyncPolicy::EveryBatch).expect("second reopen");
    assert_eq!(db.table_count(), 2);
    assert_matches_oracle(&db, &oracle);
    assert!(db.recovered_orphans().is_empty());
}
