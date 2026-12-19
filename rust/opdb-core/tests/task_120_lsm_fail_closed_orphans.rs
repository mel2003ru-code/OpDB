//! TASK-120: opening an LSM with a corrupt complete live WAL must fail before
//! deleting orphan temporary files or unlisted SST files. Only public Db and
//! WAL APIs are used; an independent BTreeMap is the read oracle.

use opdb_core::lsm::db::Db;
use opdb_core::lsm::wal::{read_wal, WAL_HEADER_LEN};
use opdb_core::lsm::SyncPolicy;
use opdb_core::{Error, Op};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// Isolated temporary directory, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "opdb-task120-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).expect("create isolated temp dir");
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

const LIVE_WAL: &str = "wal-00000002.log";
const ORPHAN_TMP: &str = "MANIFEST.tmp";
const ORPHAN_SST: &str = "sst-00000099.sst";

/// Builds a database with one flushed table plus a live WAL segment, then
/// plants an orphan temporary file and an unlisted SST file. Returns the
/// directory and the independent oracle of the expected live contents.
fn prepare(tag: &str) -> (TempDir, BTreeMap<Vec<u8>, Vec<u8>>) {
    let dir = TempDir::new(tag);
    let mut oracle: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    {
        let mut db = Db::open(dir.path(), SyncPolicy::EveryBatch).expect("open fresh db");
        db.put(b"alpha", b"flushed-1").unwrap();
        db.put(b"beta", b"flushed-2").unwrap();
        oracle.insert(b"alpha".to_vec(), b"flushed-1".to_vec());
        oracle.insert(b"beta".to_vec(), b"flushed-2".to_vec());
        db.flush().expect("flush memtable to an SSTable");
        assert_eq!(db.table_count(), 1, "flush must publish one table");

        // Live WAL segment (seq 2) holds the unflushed batch.
        db.write_batch(&[
            Op::Put(b"gamma".to_vec(), b"wal-1".to_vec()),
            Op::Put(b"delta".to_vec(), b"wal-2".to_vec()),
            Op::Delete(b"beta".to_vec()),
        ])
        .expect("append live WAL batch");
        oracle.insert(b"gamma".to_vec(), b"wal-1".to_vec());
        oracle.insert(b"delta".to_vec(), b"wal-2".to_vec());
        oracle.remove(b"beta".as_slice());
        db.close().expect("close db");
    }

    // Leftovers of a crashed flush: an orphan temp file and an unlisted SST.
    fs::write(dir.path().join(ORPHAN_TMP), b"orphan temp bytes").unwrap();
    fs::write(dir.path().join(ORPHAN_SST), b"orphan sst bytes").unwrap();
    assert!(dir.path().join(LIVE_WAL).exists(), "live WAL must exist");
    (dir, oracle)
}

/// Asserts the planted orphans are still present with their exact bytes.
fn assert_orphans_preserved(dir: &Path) {
    assert_eq!(
        fs::read(dir.join(ORPHAN_TMP)).expect("orphan temp file must survive a failed open"),
        b"orphan temp bytes"
    );
    assert_eq!(
        fs::read(dir.join(ORPHAN_SST)).expect("unlisted SST must survive a failed open"),
        b"orphan sst bytes"
    );
}

/// Checks every oracle key plus a missing key through the public read API.
fn assert_reads_match(db: &Db, oracle: &BTreeMap<Vec<u8>, Vec<u8>>) {
    for (key, value) in oracle {
        assert_eq!(
            db.try_get(key).expect("try_get must not fail"),
            Some(value.clone()),
            "value mismatch for key {:?}",
            String::from_utf8_lossy(key)
        );
    }
    assert_eq!(db.try_get(b"beta").unwrap(), None, "deleted key must stay deleted");
    assert_eq!(db.try_get(b"missing").unwrap(), None, "absent key must stay absent");
}

#[test]
fn corrupt_complete_live_wal_fails_before_deleting_orphans() {
    let (dir, oracle) = prepare("corrupt-complete");
    let wal_path = dir.path().join(LIVE_WAL);
    let original_wal = fs::read(&wal_path).expect("read live WAL");
    assert!(
        original_wal.len() > WAL_HEADER_LEN as usize,
        "live WAL must hold at least one complete record"
    );

    // Flip a byte inside the first record's payload: the record is complete
    // (all bytes present) but its checksum no longer matches.
    let mut corrupt = original_wal.clone();
    let payload_byte = WAL_HEADER_LEN as usize + 9 + 4;
    assert!(payload_byte < corrupt.len(), "payload byte must exist");
    corrupt[payload_byte] ^= 0xFF;
    fs::write(&wal_path, &corrupt).unwrap();

    // The public WAL reader classifies this as complete corruption, not a torn tail.
    match read_wal(&wal_path) {
        Err(Error::Corrupt { offset }) => {
            assert_eq!(offset, WAL_HEADER_LEN, "corruption starts at the first record");
        }
        other => panic!("expected Error::Corrupt for complete corruption, got {other:?}"),
    }

    // Opening must fail and must not touch any file.
    let open = Db::open(dir.path(), SyncPolicy::EveryBatch);
    assert!(
        matches!(open, Err(Error::Corrupt { .. })),
        "open must fail with Corrupt, got {:?}",
        open.err()
    );
    assert_eq!(fs::read(&wal_path).unwrap(), corrupt, "corrupt WAL must be unchanged");
    assert_orphans_preserved(dir.path());

    // Restore the valid WAL, reopen, and check the sorted recovered orphans.
    fs::write(&wal_path, &original_wal).unwrap();
    let db = Db::open(dir.path(), SyncPolicy::EveryBatch).expect("reopen after restoring WAL");
    let mut expected_orphans = vec![ORPHAN_SST.to_owned(), ORPHAN_TMP.to_owned()];
    expected_orphans.sort();
    assert_eq!(db.recovered_orphans(), expected_orphans);
    assert!(!dir.path().join(ORPHAN_TMP).exists(), "orphan temp file removed");
    assert!(!dir.path().join(ORPHAN_SST).exists(), "unlisted SST removed");
    assert_eq!(db.torn_tail(), None, "restored WAL has no torn tail");
    assert_reads_match(&db, &oracle);
}

#[test]
fn incomplete_wal_header_is_distinguished_from_complete_corruption() {
    let (dir, oracle) = prepare("incomplete-header");
    let wal_path = dir.path().join(LIVE_WAL);
    let original_wal = fs::read(&wal_path).expect("read live WAL");

    // A strict prefix of the current file header is an interrupted empty file,
    // not corruption: open succeeds and reports the removed name.
    let prefix = &original_wal[..4];
    fs::write(&wal_path, prefix).unwrap();
    let mut db = Db::open(dir.path(), SyncPolicy::EveryBatch).expect("incomplete header must not fail open");
    let mut expected_orphans = vec![LIVE_WAL.to_owned(), ORPHAN_SST.to_owned(), ORPHAN_TMP.to_owned()];
    expected_orphans.sort();
    assert_eq!(db.recovered_orphans(), expected_orphans);
    assert_eq!(db.torn_tail(), None);
    // The flushed table is still readable; the unflushed WAL batch is gone.
    assert_eq!(db.try_get(b"alpha").unwrap(), Some(b"flushed-1".to_vec()));
    assert_eq!(db.try_get(b"beta").unwrap(), Some(b"flushed-2".to_vec()));
    assert_eq!(db.try_get(b"gamma").unwrap(), None);
    assert_eq!(db.try_get(b"delta").unwrap(), None);
    db.close().unwrap();
    drop(db);

    // A complete header with a wrong magic is corruption, not an incomplete header.
    let mut bad_magic = original_wal.clone();
    bad_magic[0] ^= 0xFF;
    fs::write(&wal_path, &bad_magic).unwrap();
    assert!(
        matches!(read_wal(&wal_path), Err(Error::BadMagic)),
        "wrong magic must be reported as BadMagic"
    );
    let open = Db::open(dir.path(), SyncPolicy::EveryBatch);
    assert!(
        matches!(open, Err(Error::BadMagic)),
        "open must fail with BadMagic, got {:?}",
        open.err()
    );
    assert_eq!(fs::read(&wal_path).unwrap(), bad_magic, "bad-magic WAL must be unchanged");

    // Restore the valid WAL and confirm the oracle still holds.
    fs::write(&wal_path, &original_wal).unwrap();
    let db = Db::open(dir.path(), SyncPolicy::EveryBatch).expect("reopen after restoring WAL");
    assert_eq!(db.recovered_orphans(), Vec::<String>::new());
    assert_reads_match(&db, &oracle);
}
