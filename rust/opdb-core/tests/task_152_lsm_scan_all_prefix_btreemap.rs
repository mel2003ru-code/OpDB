//! TASK-152: `Db::scan_all` merges prefix sources in one pass instead of materializing a BTreeMap.
//! Uses only public APIs.

use opdb_core::lsm::db::Db;
use opdb_core::lsm::SyncPolicy;
use opdb_core::Error;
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
            "opdb-task152-{tag}-{}-{}",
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

fn open(dir: &Temp) -> Db {
    Db::open(&dir.0, SyncPolicy::Never).unwrap()
}

/// Independent oracle: newest-wins merge of `scan_limit(prefix, usize::MAX)` into a BTreeMap,
/// then tombstone filtering. `scan_limit` is a separate code path from `scan_all`.
fn reference_merge(db: &Db, prefix: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut merged: BTreeMap<Vec<u8>, Option<Vec<u8>>> = BTreeMap::new();
    for (k, v) in db.scan_limit(prefix, usize::MAX).unwrap() {
        merged.insert(k, Some(v));
    }
    merged
        .into_iter()
        .filter_map(|(k, v)| v.map(|v| (k, v)))
        .collect()
}

/// Second oracle: per-key `try_get` over every key visible in the prefix range.
fn reference_try_get(db: &Db, prefix: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut keys: Vec<Vec<u8>> = db
        .scan_limit(prefix, usize::MAX)
        .unwrap()
        .into_iter()
        .map(|(k, _)| k)
        .collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .filter_map(|k| db.try_get(&k).unwrap().map(|v| (k, v)))
        .collect()
}

fn assert_matches_reference(db: &Db, prefix: &[u8]) {
    let got = db.scan_all(prefix).unwrap();
    let expected = reference_merge(db, prefix);
    assert_eq!(got, expected, "scan_all must equal the reference merge");
    assert_eq!(got, reference_try_get(db, prefix), "scan_all must equal per-key try_get");
    let mut sorted = got.clone();
    sorted.sort();
    assert_eq!(got, sorted, "scan_all must return rows in byte order");
    assert!(got.iter().all(|(k, _)| k.starts_with(prefix)));
}

#[test]
fn scan_all_matches_reference_for_prefix_shapes() {
    let dir = Temp::new("shapes");
    let mut db = open(&dir);

    // Table 1: overlapping keys under "p/", plus keys outside the prefix.
    for i in 0..40u32 {
        db.put(format!("p/{i:04}").as_bytes(), format!("t1-{i}").as_bytes()).unwrap();
    }
    db.put(b"other/a", b"outside").unwrap();
    db.flush().unwrap();

    // Table 2: overlaps some keys, adds new ones, deletes one from table 1.
    for i in (0..40u32).step_by(3) {
        db.put(format!("p/{i:04}").as_bytes(), format!("t2-{i}").as_bytes()).unwrap();
    }
    db.delete(b"p/0001").unwrap();
    db.flush().unwrap();

    // Table 3: another overlapping layer.
    for i in (0..40u32).step_by(5) {
        db.put(format!("p/{i:04}").as_bytes(), format!("t3-{i}").as_bytes()).unwrap();
    }
    db.flush().unwrap();
    assert_eq!(db.table_count(), 3);

    // Memtable: newer values and a tombstone hiding an older SSTable value.
    db.put(b"p/0002", b"mem-0002").unwrap();
    db.delete(b"p/0005").unwrap();
    db.put(b"p/9999", b"mem-only").unwrap();

    // (1) results equal the reference merge, for every prefix shape.
    assert_matches_reference(&db, b"");
    assert_matches_reference(&db, b"p/");
    assert_matches_reference(&db, b"p/00");
    assert_matches_reference(&db, b"zzz-no-match");
    assert_matches_reference(&db, b"other/");

    // Empty prefix and no-match prefix behave as before.
    assert!(db.scan_all(b"zzz-no-match").unwrap().is_empty());
    assert_eq!(db.scan_all(b"").unwrap().len(), reference_merge(&db, b"").len());

    // Prefix matching only memtable entries.
    let mem_only = db.scan_all(b"p/9999").unwrap();
    assert_eq!(mem_only, vec![(b"p/9999".to_vec(), b"mem-only".to_vec())]);

    // (2) a tombstone in the memtable hides an older SSTable value.
    assert_eq!(db.try_get(b"p/0005").unwrap(), None);
    assert!(db.scan_all(b"p/").unwrap().iter().all(|(k, _)| k != b"p/0005"));

    // (4) scan_all after compact() returns identical rows.
    let before_compact = db.scan_all(b"p/").unwrap();
    db.compact().unwrap();
    assert_eq!(db.table_count(), 1);
    let after_compact = db.scan_all(b"p/").unwrap();
    assert_eq!(after_compact, before_compact);
    assert_matches_reference(&db, b"p/");

    // (5) scan_all on a closed Db still returns Err(Error::Closed).
    db.close().unwrap();
    assert!(matches!(db.scan_all(b"p/"), Err(Error::Closed)));
    assert!(matches!(db.scan_all(b""), Err(Error::Closed)));
}

#[test]
fn tombstone_in_newer_sstable_hides_older_sstable_value() {
    let dir = Temp::new("sst-tombstone");
    let mut db = open(&dir);

    db.put(b"k/keep", b"old-keep").unwrap();
    db.put(b"k/gone", b"old-gone").unwrap();
    db.put(b"k/update", b"old-update").unwrap();
    db.flush().unwrap();

    // Newer SSTable deletes one key and updates another.
    db.delete(b"k/gone").unwrap();
    db.put(b"k/update", b"new-update").unwrap();
    db.flush().unwrap();
    assert_eq!(db.table_count(), 2);

    let rows = db.scan_all(b"k/").unwrap();
    assert_eq!(
        rows,
        vec![
            (b"k/keep".to_vec(), b"old-keep".to_vec()),
            (b"k/update".to_vec(), b"new-update".to_vec()),
        ]
    );
    assert_eq!(db.try_get(b"k/gone").unwrap(), None);
    assert_matches_reference(&db, b"k/");

    // Compaction drops the tombstone and keeps the same visible rows.
    db.compact().unwrap();
    assert_eq!(db.scan_all(b"k/").unwrap(), rows);
    assert_matches_reference(&db, b"k/");
}

#[test]
fn scan_all_merges_four_tables_and_memtable_within_time_bound() {
    const TABLES: usize = 4;
    const KEYS_PER_TABLE: usize = 2_000;
    const MEM_KEYS: usize = 500;
    const ITERATIONS: usize = 20;
    const PREFIX: &[u8] = b"bench/";
    // Generous fixed bound: the previous BTreeMap materialization path exceeds it on this fixture.
    const BOUND: Duration = Duration::from_millis(50);

    let dir = Temp::new("bench");
    let mut db = open(&dir);

    // 4 flushed SSTables of 2,000 keys each, all sharing the common prefix, 10% tombstones.
    for t in 0..TABLES {
        for i in 0..KEYS_PER_TABLE {
            let key = format!("bench/{i:06}");
            if i % 10 == 0 {
                db.delete(key.as_bytes()).unwrap();
            } else {
                db.put(key.as_bytes(), format!("t{t}-v{i}").as_bytes()).unwrap();
            }
        }
        db.flush().unwrap();
    }
    assert_eq!(db.table_count(), TABLES);

    // Memtable of 500 keys sharing the prefix, 10% tombstones.
    for i in 0..MEM_KEYS {
        let key = format!("bench/{i:06}");
        if i % 10 == 0 {
            db.delete(key.as_bytes()).unwrap();
        } else {
            db.put(key.as_bytes(), format!("mem-v{i}").as_bytes()).unwrap();
        }
    }

    let expected = reference_merge(&db, PREFIX);
    assert!(!expected.is_empty());

    let mut times = Vec::with_capacity(ITERATIONS);
    let mut row_count = 0usize;
    for _ in 0..ITERATIONS {
        let start = Instant::now();
        let rows = db.scan_all(PREFIX).unwrap();
        times.push(start.elapsed());
        row_count = rows.len();
        assert_eq!(rows, expected, "scan_all must equal the reference merge");
    }

    assert_eq!(row_count, expected.len());
    assert_eq!(row_count, reference_try_get(&db, PREFIX).len());

    times.sort();
    let median = times[times.len() / 2];
    assert!(
        median < BOUND,
        "median scan_all time {median:?} must be below {BOUND:?} (rows: {row_count})"
    );

    // Compaction keeps the visible rows identical.
    db.compact().unwrap();
    assert_eq!(db.scan_all(PREFIX).unwrap(), expected);

    db.close().unwrap();
    assert!(matches!(db.scan_all(PREFIX), Err(Error::Closed)));
}
