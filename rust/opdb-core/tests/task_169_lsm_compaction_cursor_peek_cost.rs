//! TASK-169: bounded experiment on the cost of `lsm::compaction::merge_tables`.
//!
//! Hypothesis under test: `merge_tables` peeks every cursor twice per emitted key
//! (once to find the minimum key, once to drop duplicates), so merge work should grow
//! with tables x keys rather than with the number of distinct keys. At a fixed
//! distinct-key count K, doubling the number of overlapping flushed tables T should
//! roughly double the merge cost; a single-pass merge would stay flat in T.
//!
//! Everything here goes through public APIs only: `Db::open`, `write_batch`, `flush`,
//! `set_compaction_trigger`, `compact`, `table_count`, `scan_all`, `try_get`.
//! No private fields, no `cfg(test)` internals, no on-disk format changes.

use opdb_core::lsm::db::Db;
use opdb_core::lsm::SyncPolicy;
use opdb_core::Op;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Distinct keys per table in the scaling experiment.
const K: usize = 2048;
/// Table counts measured at fixed K.
const TABLE_COUNTS: [usize; 3] = [2, 4, 8];
/// Timed repeats per (K, T) point; the minimum is reported to reduce scheduler noise.
const REPEATS: usize = 7;
/// Untimed warm-up runs per (K, T) point, discarded before timing.
const WARMUP: usize = 1;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

/// Self-cleaning temporary directory (std only).
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "opdb-task169-{tag}-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }

    fn path(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Deterministic key bytes for index `i`.
fn key(i: usize) -> Vec<u8> {
    format!("key-{i:06}").into_bytes()
}

/// Deterministic value bytes for table generation `t` and key index `i`.
fn value(t: usize, i: usize) -> Vec<u8> {
    format!("value-t{t:02}-k{i:06}").into_bytes()
}

/// Builds `tables` overlapping flushed SSTables, each holding the same K keys with a
/// newer value than the previous table. Returns the expected newest-wins map.
fn build_overlapping_tables(db: &mut Db, tables: usize) -> BTreeMap<Vec<u8>, Vec<u8>> {
    let mut expected: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    for t in 0..tables {
        let mut ops: Vec<Op> = Vec::with_capacity(K);
        for i in 0..K {
            let k = key(i);
            let v = value(t, i);
            ops.push(Op::Put(k.clone(), v.clone()));
            expected.insert(k, v);
        }
        db.write_batch(&ops).expect("write_batch");
        db.flush().expect("flush");
    }
    expected
}

/// One measured (K, T) point.
struct Point {
    tables: usize,
    before: usize,
    after: usize,
    distinct: usize,
    elapsed: Duration,
}

/// Runs one (K, T) point: build T overlapping tables, compact, verify results.
fn measure_point(tables: usize) -> Point {
    let dir = TempDir::new(&format!("scale-t{tables}"));
    let mut db = Db::open(dir.path(), SyncPolicy::Never).expect("open");
    // Automatic compaction must be off so the T tables really exist before compact().
    db.set_compaction_trigger(None);

    let expected = build_overlapping_tables(&mut db, tables);
    assert_eq!(expected.len(), K, "reference map must hold K distinct keys");

    let before = db.table_count();
    assert_eq!(before, tables, "one flushed table per generation");

    // Pre-compaction reads must already agree with the reference (newest wins).
    let pre_scan = db.scan_all(b"").expect("scan_all before compact");
    let expected_vec: Vec<(Vec<u8>, Vec<u8>)> =
        expected.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    assert_eq!(pre_scan, expected_vec);

    let start = Instant::now();
    db.compact().expect("compact");
    let elapsed = start.elapsed();

    let after = db.table_count();
    assert_eq!(after, 1, "compaction merges every table into one");

    // Output equality against the independent BTreeMap oracle: a speedup must not
    // come from wrong results.
    let post_scan = db.scan_all(b"").expect("scan_all after compact");
    assert_eq!(post_scan, expected_vec, "merged scan_all must equal newest-wins reference");

    // try_get must return the newest value for every key.
    for (k, v) in &expected {
        assert_eq!(db.try_get(k).expect("try_get"), Some(v.clone()), "try_get newest value");
    }

    let distinct = post_scan.len();
    assert_eq!(distinct, K, "distinct key count is fixed at K");

    // Close explicitly, but never let a failing assertion above leave the handle
    // (and its directory lock) open until the end of the test.
    let close_result = db.close();
    drop(db);
    close_result.expect("close");
    Point { tables, before, after, distinct, elapsed }
}

#[test]
fn compaction_merge_cost_scales_with_table_count() {
    let mut points: Vec<Point> = Vec::new();
    for &tables in &TABLE_COUNTS {
        // Warm up first so page cache and allocator state are not part of the timing.
        for _ in 0..WARMUP {
            let _ = measure_point(tables);
        }
        // Repeat and keep the minimum wall time to damp scheduler noise.
        let mut best: Option<Point> = None;
        for _ in 0..REPEATS {
            let p = measure_point(tables);
            best = Some(match best {
                Some(prev) if prev.elapsed <= p.elapsed => prev,
                _ => p,
            });
        }
        let p = best.expect("at least one repeat");
        println!(
            "TASK-169 K={K} T={} table_count_before={} table_count_after={} distinct_keys={} compact_wall_us={}",
            p.tables,
            p.before,
            p.after,
            p.distinct,
            p.elapsed.as_micros()
        );
        points.push(p);
    }

    // Report the measured scaling and assert the acceptance criterion: the cost
    // proxy must be monotone non-decreasing in T. The workload is large (K=2048)
    // and each point is the minimum of 7 timed runs after a warm-up, so scheduler
    // noise is damped while the assertion stays strict.
    for pair in points.windows(2) {
        let monotone = pair[1].elapsed >= pair[0].elapsed;
        println!(
            "TASK-169 scaling T={} -> T={}: compact_wall_us {} -> {} (monotone_non_decreasing={})",
            pair[0].tables,
            pair[1].tables,
            pair[0].elapsed.as_micros(),
            pair[1].elapsed.as_micros(),
            monotone
        );
        assert!(
            monotone,
            "compact cost proxy must be monotone non-decreasing in T: T={} took {}us but T={} took {}us",
            pair[0].tables,
            pair[0].elapsed.as_micros(),
            pair[1].tables,
            pair[1].elapsed.as_micros()
        );
    }

    // Report the T=8 / T=2 ratio. The hypothesis predicts ~4 (linear in table count);
    // a single-pass merge would stay near 1. Timing is noisy, so this is reported,
    // not asserted as a hard threshold.
    let t2 = points.iter().find(|p| p.tables == 2).expect("T=2 point");
    let t8 = points.iter().find(|p| p.tables == 8).expect("T=8 point");
    let ratio = t8.elapsed.as_secs_f64() / t2.elapsed.as_secs_f64().max(f64::EPSILON);
    println!(
        "TASK-169 ratio T=8/T=2 = {ratio:.3} (hypothesis predicts ~4; single-pass merge ~1)"
    );
    assert!(ratio.is_finite() && ratio > 0.0, "ratio must be a positive finite number");
}

#[test]
fn compaction_with_fewer_than_two_tables_is_a_noop() {
    // Zero tables.
    let dir = TempDir::new("noop-zero");
    let mut db = Db::open(dir.path(), SyncPolicy::Never).expect("open");
    db.set_compaction_trigger(None);
    assert_eq!(db.table_count(), 0);
    db.compact().expect("compact with zero tables");
    assert_eq!(db.table_count(), 0, "compact with zero tables must be a no-op");
    db.close().expect("close");

    // One table.
    let dir = TempDir::new("noop-one");
    let mut db = Db::open(dir.path(), SyncPolicy::Never).expect("open");
    db.set_compaction_trigger(None);
    db.write_batch(&[Op::Put(key(0), value(0, 0))]).expect("write_batch");
    db.flush().expect("flush");
    assert_eq!(db.table_count(), 1);
    db.compact().expect("compact with one table");
    assert_eq!(db.table_count(), 1, "compact with one table must be a no-op");
    assert_eq!(db.try_get(&key(0)).expect("try_get"), Some(value(0, 0)));
    db.close().expect("close");
}

#[test]
fn tombstone_in_newest_table_is_absent_after_compaction() {
    let dir = TempDir::new("tombstone");
    let mut db = Db::open(dir.path(), SyncPolicy::Never).expect("open");
    db.set_compaction_trigger(None);

    let deleted = key(0);
    let kept = key(1);

    // Oldest table: both keys present.
    db.write_batch(&[
        Op::Put(deleted.clone(), b"old-value".to_vec()),
        Op::Put(kept.clone(), b"kept-old".to_vec()),
    ])
    .expect("write_batch oldest");
    db.flush().expect("flush oldest");

    // Newest table: delete one key, update the other.
    db.write_batch(&[
        Op::Delete(deleted.clone()),
        Op::Put(kept.clone(), b"kept-new".to_vec()),
    ])
    .expect("write_batch newest");
    db.flush().expect("flush newest");

    assert_eq!(db.table_count(), 2);
    assert_eq!(db.try_get(&deleted).expect("try_get deleted"), None);

    db.compact().expect("compact");
    assert_eq!(db.table_count(), 1);

    let scan = db.scan_all(b"").expect("scan_all");
    assert!(
        scan.iter().all(|(k, _)| k != &deleted),
        "key deleted in the newest table must be absent from scan_all after compaction"
    );
    assert_eq!(scan, vec![(kept.clone(), b"kept-new".to_vec())]);
    assert_eq!(db.try_get(&deleted).expect("try_get deleted after compact"), None);
    assert_eq!(db.try_get(&kept).expect("try_get kept"), Some(b"kept-new".to_vec()));

    db.close().expect("close");
}
