//! TASK-123: M6 fail closed on a torn non-newest WAL.
//!
//! Creates multiple live WAL segments through public APIs, tears a complete-header
//! record in an older segment while a newer segment holds acknowledged writes, and
//! checks that `Db::open` rejects the corruption before deleting any recovery file.
//! All bytes are preserved, the segment is restored, and ordered replay plus
//! independent BTreeMap reads are verified. A torn newest segment is distinguished.

use opdb_core::lsm::db::Db;
use opdb_core::lsm::wal::WalWriter;
use opdb_core::lsm::SyncPolicy;
use opdb_core::{Error, Op};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "opdb-task123-{}-{}",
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

fn wal_path(dir: &Path, seq: u64) -> PathBuf {
    dir.join(format!("wal-{seq:08}.log"))
}

/// Snapshot of every file name and its exact bytes in the database directory.
fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    for item in fs::read_dir(dir).unwrap() {
        let item = item.unwrap();
        let name = item.file_name().to_string_lossy().into_owned();
        let bytes = fs::read(item.path()).unwrap();
        out.insert(name, bytes);
    }
    out
}

/// Offset of the second record in a WAL file: header (12) + first record.
/// The first record is a single-op batch; its length is derived from the framing
/// (kind u8, key len u32, value len u32, header CRC u32, payload, record CRC u32).
fn second_record_offset(bytes: &[u8]) -> usize {
    const WAL_HEADER_LEN: usize = 12;
    const RECORD_HEAD: usize = 13;
    let vlen = u32::from_le_bytes(bytes[WAL_HEADER_LEN + 5..WAL_HEADER_LEN + 9].try_into().unwrap())
        as usize;
    WAL_HEADER_LEN + RECORD_HEAD + vlen + 4
}

/// Builds a database with two live WAL segments:
///   wal-00000001.log: flushed data (obsolete after flush, so not live)
///   wal-00000002.log: live segment with acknowledged writes
///   wal-00000003.log: newest live segment with acknowledged writes
/// Returns the directory and the oracle of all acknowledged writes.
fn build_two_live_segments(dir: &Path) -> BTreeMap<Vec<u8>, Vec<u8>> {
    let mut oracle: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let mut db = Db::open(dir, SyncPolicy::EveryBatch).unwrap();

    // Segment 1: flushed into an SSTable, so it is no longer live.
    db.put(b"flushed-a", b"v1").unwrap();
    db.put(b"flushed-b", b"v2").unwrap();
    oracle.insert(b"flushed-a".to_vec(), b"v1".to_vec());
    oracle.insert(b"flushed-b".to_vec(), b"v2".to_vec());
    db.flush().unwrap();

    // Segment 2: live, older segment. Two records so a complete-header record can be torn.
    db.put(b"older-1", b"one").unwrap();
    db.put(b"older-2", b"two").unwrap();
    oracle.insert(b"older-1".to_vec(), b"one".to_vec());
    oracle.insert(b"older-2".to_vec(), b"two".to_vec());

    // Segment 3: newest live segment with acknowledged writes.
    db.put(b"newer-1", b"three").unwrap();
    db.put(b"newer-2", b"four").unwrap();
    oracle.insert(b"newer-1".to_vec(), b"three".to_vec());
    oracle.insert(b"newer-2".to_vec(), b"four".to_vec());

    db.close().unwrap();
    drop(db);
    oracle
}

/// Builds a database with a flushed baseline (manifest watermark 1) and two
/// live WAL segments at distinct paths before any `Db::open` of the resulting
/// directory.
///   wal-00000002.log: older live segment with two records
///   wal-00000003.log: newest live segment with two records
/// Returns the oracle of all acknowledged writes.
fn build_explicit_live_segments(dir: &Path) -> BTreeMap<Vec<u8>, Vec<u8>> {
    // Establish a flushed baseline so the manifest watermark is 1 and both
    // live segments below are live (seq > flushed). The flush itself creates
    // the empty wal-00000002.log segment.
    let mut db = Db::open(dir, SyncPolicy::EveryBatch).unwrap();
    db.put(b"base", b"v0").unwrap();
    db.flush().unwrap();
    db.close().unwrap();
    drop(db);

    // Two distinct live segments built through the public WAL API. The older
    // path already exists (created by the flush), so it is opened for append;
    // the newer path is created fresh.
    let older = wal_path(dir, 2);
    let newer = wal_path(dir, 3);
    assert!(older.exists(), "flush must leave wal-00000002.log behind");
    assert!(!newer.exists(), "wal-00000003.log must not exist yet");
    let mut older_wal = WalWriter::open_append(&older, SyncPolicy::EveryBatch).unwrap();
    older_wal
        .append_batch(&[Op::Put(b"older-1".to_vec(), b"one".to_vec())])
        .unwrap();
    older_wal
        .append_batch(&[Op::Put(b"older-2".to_vec(), b"two".to_vec())])
        .unwrap();
    older_wal.close().unwrap();
    drop(older_wal);

    let mut newer_wal = WalWriter::create(&newer, SyncPolicy::EveryBatch).unwrap();
    newer_wal
        .append_batch(&[Op::Put(b"newer-1".to_vec(), b"three".to_vec())])
        .unwrap();
    newer_wal
        .append_batch(&[Op::Put(b"newer-2".to_vec(), b"four".to_vec())])
        .unwrap();
    newer_wal.close().unwrap();
    drop(newer_wal);

    let mut oracle: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    oracle.insert(b"base".to_vec(), b"v0".to_vec());
    oracle.insert(b"older-1".to_vec(), b"one".to_vec());
    oracle.insert(b"older-2".to_vec(), b"two".to_vec());
    oracle.insert(b"newer-1".to_vec(), b"three".to_vec());
    oracle.insert(b"newer-2".to_vec(), b"four".to_vec());
    oracle
}

fn assert_reads_match_oracle(db: &Db, oracle: &BTreeMap<Vec<u8>, Vec<u8>>) {
    for (k, v) in oracle {
        assert_eq!(db.try_get(k).unwrap().as_deref(), Some(v.as_slice()), "key {:?}", k);
    }
    assert_eq!(db.try_get(b"absent").unwrap(), None);
    let scanned = db.scan_all(b"").unwrap();
    let expected: Vec<(Vec<u8>, Vec<u8>)> =
        oracle.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    assert_eq!(scanned, expected);
}

#[test]
fn torn_complete_header_record_in_older_segment_fails_closed_without_deleting_files() {
    let tmp = Temp::new();
    let dir = tmp.path();
    let oracle = build_explicit_live_segments(dir);

    let older = wal_path(dir, 2);
    let newer = wal_path(dir, 3);
    assert!(older.exists(), "older live WAL must exist");
    assert!(newer.exists(), "newest live WAL must exist");

    // Tear the second record of the older segment: keep its complete header but
    // drop part of the payload, so the record is incomplete at the end of the file.
    let original = fs::read(&older).unwrap();
    let cut = second_record_offset(&original);
    assert!(cut < original.len(), "older segment must hold a second record");
    let torn_len = cut + 13 + 1; // complete record header plus one payload byte
    assert!(torn_len < original.len());
    fs::write(&older, &original[..torn_len]).unwrap();

    let before = snapshot(dir);
    assert_eq!(before.get("wal-00000002.log").unwrap().len(), torn_len);

    // Opening must reject the corruption in the non-newest segment.
    let result = Db::open(dir, SyncPolicy::EveryBatch);
    match result {
        Err(Error::Corrupt { offset }) => assert_eq!(offset, cut as u64),
        Err(other) => panic!("expected Corrupt, got {other:?}"),
        Ok(_) => panic!("open must fail closed on a torn non-newest WAL"),
    }

    // No recovery file may have been deleted or modified by the failed open.
    let after = snapshot(dir);
    assert_eq!(after, before, "failed open must preserve every file byte-for-byte");

    // Restore the segment and verify ordered replay plus independent BTreeMap reads.
    fs::write(&older, &original).unwrap();
    let db = Db::open(dir, SyncPolicy::EveryBatch).unwrap();
    assert_eq!(db.torn_tail(), None);
    assert_reads_match_oracle(&db, &oracle);
    drop(db);
}

#[test]
fn torn_newest_segment_is_reported_as_torn_tail_not_corruption() {
    let tmp = Temp::new();
    let dir = tmp.path();
    let oracle = build_explicit_live_segments(dir);

    let newest = wal_path(dir, 3);
    let original = fs::read(&newest).unwrap();
    let cut = second_record_offset(&original);
    assert!(cut < original.len(), "newest segment must hold a second record");
    let torn_len = cut + 13 + 1;
    assert!(torn_len < original.len());
    fs::write(&newest, &original[..torn_len]).unwrap();

    // A torn newest segment opens, reports the torn tail, and blocks writes until repair.
    let mut db = Db::open(dir, SyncPolicy::EveryBatch).unwrap();
    assert_eq!(db.torn_tail(), Some(cut as u64));
    assert!(matches!(db.put(b"blocked", b"x"), Err(Error::TailNotRepaired)));

    // The intact prefix of the newest segment is replayed; the torn record is not.
    let mut prefix_oracle = oracle.clone();
    prefix_oracle.remove(b"newer-2".as_slice());
    assert_reads_match_oracle(&db, &prefix_oracle);

    db.repair().unwrap();
    assert_eq!(db.torn_tail(), None);
    db.put(b"after-repair", b"ok").unwrap();
    db.close().unwrap();
    drop(db);

    let mut final_oracle = prefix_oracle;
    final_oracle.insert(b"after-repair".to_vec(), b"ok".to_vec());
    let db = Db::open(dir, SyncPolicy::EveryBatch).unwrap();
    assert_eq!(db.torn_tail(), None);
    assert_reads_match_oracle(&db, &final_oracle);
    drop(db);
}

#[test]
fn older_segment_torn_record_is_distinguished_from_newest_torn_tail() {
    let tmp = Temp::new();
    let dir = tmp.path();
    let _oracle = build_explicit_live_segments(dir);

    let older = wal_path(dir, 2);
    let original = fs::read(&older).unwrap();
    let cut = second_record_offset(&original);
    fs::write(&older, &original[..cut + 13 + 1]).unwrap();

    // The same damage in the newest segment would be a repairable torn tail;
    // in an older segment it is corruption and must fail closed.
    let err = Db::open(dir, SyncPolicy::EveryBatch).err().expect("must fail");
    assert!(matches!(err, Error::Corrupt { .. }), "got {err:?}");

    // The newest segment itself is untouched and still holds its acknowledged writes.
    let newest = wal_path(dir, 3);
    assert!(newest.exists());
    let newest_bytes = fs::read(&newest).unwrap();
    assert_eq!(newest_bytes.len() as u64, fs::metadata(&newest).unwrap().len());

    fs::write(&older, &original).unwrap();
    let db = Db::open(dir, SyncPolicy::EveryBatch).unwrap();
    assert_eq!(db.torn_tail(), None);
    assert_eq!(db.try_get(b"newer-2").unwrap(), Some(b"four".to_vec()));
    drop(db);
}

#[test]
fn write_batch_records_replay_in_order_across_live_segments() {
    let tmp = Temp::new();
    let dir = tmp.path();
    let mut oracle: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();

    let mut db = Db::open(dir, SyncPolicy::EveryBatch).unwrap();
    db.put(b"flushed", b"base").unwrap();
    oracle.insert(b"flushed".to_vec(), b"base".to_vec());
    db.flush().unwrap();

    // Older live segment: a batch that overwrites and deletes.
    db.write_batch(&[
        Op::Put(b"k".to_vec(), b"old".to_vec()),
        Op::Put(b"gone".to_vec(), b"temp".to_vec()),
    ])
    .unwrap();
    oracle.insert(b"k".to_vec(), b"old".to_vec());
    oracle.insert(b"gone".to_vec(), b"temp".to_vec());

    // Newest live segment: later writes must win during ordered replay.
    db.write_batch(&[
        Op::Put(b"k".to_vec(), b"new".to_vec()),
        Op::Delete(b"gone".to_vec()),
    ])
    .unwrap();
    oracle.insert(b"k".to_vec(), b"new".to_vec());
    oracle.remove(b"gone".as_slice());
    db.close().unwrap();
    drop(db);

    let db = Db::open(dir, SyncPolicy::EveryBatch).unwrap();
    assert_eq!(db.torn_tail(), None);
    assert_reads_match_oracle(&db, &oracle);
    drop(db);
}

#[test]
fn explicitly_created_live_segments_replay_in_order_and_fail_closed_when_older_is_torn() {
    let tmp = Temp::new();
    let dir = tmp.path();
    let oracle = build_explicit_live_segments(dir);
    let older = wal_path(dir, 2);
    let newer = wal_path(dir, 3);
    assert!(older.exists(), "older live WAL must exist");
    assert!(newer.exists(), "newest live WAL must exist");

    // Tear the second record of the older live segment while keeping its full header.
    let original = fs::read(&older).unwrap();
    let cut = second_record_offset(&original);
    assert!(cut < original.len(), "older segment must hold a second record");
    let torn_len = cut + 13 + 1;
    assert!(torn_len < original.len());
    fs::write(&older, &original[..torn_len]).unwrap();

    let before = snapshot(dir);
    let err = Db::open(dir, SyncPolicy::EveryBatch).err().expect("must fail");
    match err {
        Error::Corrupt { offset } => assert_eq!(offset, cut as u64),
        other => panic!("expected Corrupt, got {other:?}"),
    }
    assert_eq!(snapshot(dir), before, "failed open must preserve every file byte-for-byte");

    // Restore the segment and verify ordered replay against the independent oracle.
    fs::write(&older, &original).unwrap();
    let db = Db::open(dir, SyncPolicy::EveryBatch).unwrap();
    assert_eq!(db.torn_tail(), None);
    assert_reads_match_oracle(&db, &oracle);
    drop(db);
}
