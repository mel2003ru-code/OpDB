//! TASK-118: ordered recovery of multiple complete live WAL segments.
//!
//! Builds several live WAL segments with the public `WalWriter` API (no flush, so every
//! segment stays live), including overwrites and tombstones that span segments, then appends
//! an incomplete final record. Recovery through `Db::open` must replay the segments oldest
//! first, report the torn tail, and refuse writes until `Db::repair`. After repair, new
//! writes must land in the newest segment and survive two reopens. Point reads and ordered
//! scans are compared against an independent `BTreeMap` oracle.

use opdb_core::lsm::db::Db;
use opdb_core::lsm::wal::{read_wal, WalWriter};
use opdb_core::lsm::SyncPolicy;
use opdb_core::{Error, Op};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

/// Temporary directory removed on drop.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!(
            "opdb-task118-{tag}-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        TempDir { path }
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

fn wal_path(dir: &Path, seq: u64) -> PathBuf {
    dir.join(format!("wal-{seq:08}.log"))
}

/// Independent oracle: applies a batch to a plain map, tombstones remove the key.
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

/// Expected ordered scan for a prefix, derived only from the oracle.
fn expected_scan(oracle: &BTreeMap<Vec<u8>, Vec<u8>>, prefix: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    oracle
        .iter()
        .filter(|(k, _)| k.starts_with(prefix))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// Compares every oracle key plus a few absent keys, and ordered scans for several prefixes.
fn assert_matches_oracle(db: &Db, oracle: &BTreeMap<Vec<u8>, Vec<u8>>, context: &str) {
    for (k, v) in oracle {
        assert_eq!(
            db.try_get(k).expect("try_get"),
            Some(v.clone()),
            "{context}: point read of {:?}",
            String::from_utf8_lossy(k)
        );
    }
    for absent in [b"absent".as_slice(), b"a".as_slice(), b"zz".as_slice()] {
        if !oracle.contains_key(absent) {
            assert_eq!(
                db.try_get(absent).expect("try_get"),
                None,
                "{context}: absent key {:?}",
                String::from_utf8_lossy(absent)
            );
        }
    }
    for prefix in [b"".as_slice(), b"a".as_slice(), b"b".as_slice(), b"c".as_slice()] {
        assert_eq!(
            db.scan_all(prefix).expect("scan_all"),
            expected_scan(oracle, prefix),
            "{context}: ordered scan for prefix {:?}",
            String::from_utf8_lossy(prefix)
        );
    }
}

/// Appends one batch to a live segment and mirrors it into the oracle.
fn append(wal: &mut WalWriter, oracle: &mut BTreeMap<Vec<u8>, Vec<u8>>, ops: &[Op]) {
    wal.append_batch(ops).expect("append batch");
    apply_oracle(oracle, ops);
}

#[test]
fn live_wal_segments_replay_in_order_and_repair_torn_tail() {
    let tmp = TempDir::new("live-wal-order");
    let dir = tmp.path();
    let policy = SyncPolicy::EveryBatch;
    let mut oracle: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();

    // Segment 1: initial values, including keys that later segments overwrite or delete.
    let mut wal1 = WalWriter::create(wal_path(dir, 1), policy).expect("create wal 1");
    append(
        &mut wal1,
        &mut oracle,
        &[
            Op::Put(b"a1".to_vec(), b"v1".to_vec()),
            Op::Put(b"a2".to_vec(), b"v1".to_vec()),
            Op::Put(b"b1".to_vec(), b"v1".to_vec()),
            Op::Put(b"c1".to_vec(), b"v1".to_vec()),
        ],
    );
    append(
        &mut wal1,
        &mut oracle,
        &[
            Op::Put(b"a3".to_vec(), b"v1".to_vec()),
            Op::Put(b"b2".to_vec(), b"v1".to_vec()),
        ],
    );
    wal1.close().expect("close wal 1");

    // Segment 2: overwrites and tombstones of keys written in segment 1.
    let mut wal2 = WalWriter::create(wal_path(dir, 2), policy).expect("create wal 2");
    append(
        &mut wal2,
        &mut oracle,
        &[
            Op::Put(b"a1".to_vec(), b"v2".to_vec()),
            Op::Delete(b"a2".to_vec()),
            Op::Put(b"b1".to_vec(), b"v2".to_vec()),
            Op::Put(b"c2".to_vec(), b"v2".to_vec()),
        ],
    );
    append(
        &mut wal2,
        &mut oracle,
        &[
            Op::Delete(b"b2".to_vec()),
            Op::Put(b"a4".to_vec(), b"v2".to_vec()),
        ],
    );
    wal2.close().expect("close wal 2");

    // Segment 3: overwrites a key deleted in segment 2 and deletes a key written there.
    let mut wal3 = WalWriter::create(wal_path(dir, 3), policy).expect("create wal 3");
    append(
        &mut wal3,
        &mut oracle,
        &[
            Op::Put(b"a2".to_vec(), b"v3".to_vec()),
            Op::Delete(b"c2".to_vec()),
            Op::Put(b"b3".to_vec(), b"v3".to_vec()),
        ],
    );
    append(
        &mut wal3,
        &mut oracle,
        &[
            Op::Put(b"a1".to_vec(), b"v3".to_vec()),
            Op::Delete(b"c1".to_vec()),
        ],
    );
    wal3.close().expect("close wal 3");

    // Segment 4 (newest live segment): complete records, then an incomplete final record.
    let mut wal4 = WalWriter::create(wal_path(dir, 4), policy).expect("create wal 4");
    append(
        &mut wal4,
        &mut oracle,
        &[
            Op::Put(b"b1".to_vec(), b"v4".to_vec()),
            Op::Put(b"c3".to_vec(), b"v4".to_vec()),
        ],
    );
    append(
        &mut wal4,
        &mut oracle,
        &[
            Op::Delete(b"a3".to_vec()),
            Op::Put(b"a5".to_vec(), b"v4".to_vec()),
        ],
    );
    let torn_offset = wal4.bytes_written();
    wal4.close().expect("close wal 4");

    // Append a truncated record (a valid record header prefix, no payload) to the newest segment.
    let newest = wal_path(dir, 4);
    let mut bytes = fs::read(&newest).expect("read newest wal");
    assert_eq!(bytes.len() as u64, torn_offset, "newest segment ends at last good record");
    bytes.extend_from_slice(&[3u8, 0, 0, 0, 0]);
    fs::write(&newest, &bytes).expect("write torn tail");

    // All four segments are live: no flush happened, so nothing is obsolete.
    for seq in 1..=4u64 {
        assert!(wal_path(dir, seq).exists(), "wal-{seq:08}.log must exist");
    }

    // First open: segments replay oldest first, the torn tail is reported and blocks writes.
    let mut db = Db::open(dir, policy).expect("open with torn tail");
    assert_eq!(db.table_count(), 0, "no tables were flushed");
    assert_eq!(db.torn_tail(), Some(torn_offset), "torn tail offset in newest segment");
    assert_matches_oracle(&db, &oracle, "after first open");
    assert!(
        matches!(db.put(b"blocked", b"x"), Err(Error::TailNotRepaired)),
        "writes must be refused until repair"
    );
    assert!(
        matches!(
            db.write_batch(&[Op::Put(b"blocked".to_vec(), b"x".to_vec())]),
            Err(Error::TailNotRepaired)
        ),
        "batches must be refused until repair"
    );
    assert_eq!(db.try_get(b"blocked").expect("try_get"), None);

    // Repair cuts the torn tail; the intact prefix stays and writes are accepted again.
    db.repair().expect("repair torn tail");
    assert_eq!(db.torn_tail(), None, "torn tail cleared by repair");
    assert_matches_oracle(&db, &oracle, "after repair");

    // Writes after repair must land in the newest live segment and survive reopens.
    let repaired_len = fs::metadata(&newest).expect("stat repaired wal").len();
    assert_eq!(repaired_len, torn_offset, "repair cuts the torn tail back to the last good record");
    let post_repair: Vec<Vec<Op>> = vec![
        vec![
            Op::Put(b"a1".to_vec(), b"v5".to_vec()),
            Op::Put(b"b4".to_vec(), b"v5".to_vec()),
        ],
        vec![
            Op::Delete(b"b3".to_vec()),
            Op::Put(b"c4".to_vec(), b"v5".to_vec()),
        ],
    ];
    for ops in &post_repair {
        db.write_batch(ops).expect("write after repair");
        apply_oracle(&mut oracle, ops);
    }
    // The post-repair batches must be appended to the newest existing segment:
    // it grew, no new segment appeared, and replaying it yields the new batches.
    let grown_len = fs::metadata(&newest).expect("stat newest wal").len();
    assert!(grown_len > repaired_len, "newest segment must grow after repair");
    let mut wal_names: Vec<String> = fs::read_dir(dir)
        .expect("read dir")
        .map(|e| e.expect("dir entry").file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("wal-") && n.ends_with(".log"))
        .collect();
    wal_names.sort();
    assert_eq!(
        wal_names,
        vec![
            "wal-00000001.log".to_string(),
            "wal-00000002.log".to_string(),
            "wal-00000003.log".to_string(),
            "wal-00000004.log".to_string(),
        ],
        "no additional WAL segment may appear after repair"
    );
    let replay = read_wal(&newest).expect("replay newest segment");
    assert_eq!(replay.torn_tail, None, "repaired segment has no torn tail");
    assert_eq!(replay.valid_end, grown_len, "replay consumes the whole grown segment");
    assert_eq!(
        replay.batches.len(),
        4,
        "two pre-repair batches plus two post-repair batches in the newest segment"
    );
    assert_eq!(replay.batches[2], post_repair[0], "first post-repair batch in newest segment");
    assert_eq!(replay.batches[3], post_repair[1], "second post-repair batch in newest segment");
    assert_matches_oracle(&db, &oracle, "after post-repair writes");
    db.close().expect("close after repair");
    drop(db);

    // Reopen 1: the repaired newest segment is replayed after the older live segments.
    let mut db = Db::open(dir, policy).expect("first reopen");
    assert_eq!(db.torn_tail(), None, "no torn tail after repair");
    assert_eq!(db.table_count(), 0, "still no tables");
    assert_matches_oracle(&db, &oracle, "first reopen");
    db.close().expect("close first reopen");
    drop(db);

    // Reopen 2: exact recovered state is stable across a second reopen.
    let db = Db::open(dir, policy).expect("second reopen");
    assert_eq!(db.torn_tail(), None, "no torn tail on second reopen");
    assert_eq!(db.table_count(), 0, "still no tables on second reopen");
    assert_matches_oracle(&db, &oracle, "second reopen");

    // The oracle itself must reflect the cross-segment overwrites and tombstones.
    assert_eq!(oracle.get(b"a1".as_slice()), Some(&b"v5".to_vec()));
    assert_eq!(oracle.get(b"a2".as_slice()), Some(&b"v3".to_vec()));
    assert_eq!(oracle.get(b"a3".as_slice()), None);
    assert_eq!(oracle.get(b"b1".as_slice()), Some(&b"v4".to_vec()));
    assert_eq!(oracle.get(b"b2".as_slice()), None);
    assert_eq!(oracle.get(b"b3".as_slice()), None);
    assert_eq!(oracle.get(b"c1".as_slice()), None);
    assert_eq!(oracle.get(b"c2".as_slice()), None);
    assert_eq!(oracle.get(b"c3".as_slice()), Some(&b"v4".to_vec()));
    assert_eq!(oracle.get(b"c4".as_slice()), Some(&b"v5".to_vec()));
}
