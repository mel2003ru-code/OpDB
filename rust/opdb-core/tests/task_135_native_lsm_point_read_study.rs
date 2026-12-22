//! TASK-135: bounded native LSM point-read research study.
//!
//! This test measures native point-read latency of the existing public `Db` API
//! across several `table_count` levels. It makes NO timing assertions and NO
//! performance claims: it only records raw numbers. Every returned value is
//! checked against an independent `BTreeMap` oracle, and missing keys must
//! return `None`.
//!
//! The SQLite paired comparison is a separate documented protocol (see the
//! report accompanying this task) and is deliberately NOT run here.

use opdb_core::lsm::db::Db;
use opdb_core::lsm::SyncPolicy;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Bounded dataset: number of live keys.
const KEY_COUNT: usize = 2_000;
/// Keys per flushed SSTable, so each flush produces one table.
const KEYS_PER_TABLE: usize = 250;
/// Number of point reads per table_count level (deterministic sequence).
const READS_PER_LEVEL: usize = 4_000;
/// Number of missing keys probed per level.
const MISSING_READS: usize = 500;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "opdb-task135-{tag}-{}-{n}",
            std::process::id()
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

/// Deterministic key bytes for index `i`.
fn key_for(i: usize) -> Vec<u8> {
    format!("key-{i:08}").into_bytes()
}

/// Deterministic value bytes for index `i`.
fn value_for(i: usize) -> Vec<u8> {
    format!("value-{i:08}-payload").into_bytes()
}

/// Deterministic read sequence over live keys (LCG, fixed seed).
fn read_sequence(count: usize) -> Vec<usize> {
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        out.push((state >> 33) as usize % KEY_COUNT);
    }
    out
}

/// Deterministic missing keys that are never inserted.
fn missing_keys() -> Vec<Vec<u8>> {
    (0..MISSING_READS)
        .map(|i| format!("missing-{i:08}").into_bytes())
        .collect()
}

/// Build the oracle and the dataset, load it through the public API, and
/// flush every `KEYS_PER_TABLE` keys so the database holds multiple tables.
fn build_dataset(dir: &TempDir) -> (Db, BTreeMap<Vec<u8>, Vec<u8>>, Duration, u64) {
    let mut oracle: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let mut dataset_bytes: u64 = 0;
    for i in 0..KEY_COUNT {
        let k = key_for(i);
        let v = value_for(i);
        dataset_bytes += (k.len() + v.len()) as u64;
        oracle.insert(k, v);
    }

    let build_start = Instant::now();
    let mut db = Db::open(&dir.0, SyncPolicy::Never).expect("open db");
    for (i, (k, v)) in oracle.iter().enumerate() {
        db.put(k, v).expect("put");
        if (i + 1) % KEYS_PER_TABLE == 0 {
            db.flush().expect("flush");
        }
    }
    // Flush any remainder so every key lives in a table.
    db.flush().expect("final flush");
    let build_time = build_start.elapsed();
    (db, oracle, build_time, dataset_bytes)
}

/// Run the point-read loop at the current `table_count` level, verifying every
/// value against the oracle. Returns (per-read durations, total duration).
fn measure_level(
    db: &Db,
    oracle: &BTreeMap<Vec<u8>, Vec<u8>>,
    sequence: &[usize],
    missing: &[Vec<u8>],
) -> (Vec<Duration>, Duration) {
    let mut per_read = Vec::with_capacity(sequence.len() + missing.len());
    let total_start = Instant::now();

    for &idx in sequence {
        let k = key_for(idx);
        let expected = oracle.get(&k).expect("oracle has key");
        let t0 = Instant::now();
        let got = db.try_get(&k).expect("try_get");
        per_read.push(t0.elapsed());
        assert_eq!(got.as_ref(), Some(expected), "value mismatch for key {idx}");
        // Cross-check the panicking accessor on a subset to keep the loop bounded.
        if idx % 97 == 0 {
            assert_eq!(db.get(&k).as_ref(), Some(expected), "get mismatch for key {idx}");
        }
    }

    for k in missing {
        let t0 = Instant::now();
        let got = db.try_get(k).expect("try_get missing");
        per_read.push(t0.elapsed());
        assert_eq!(got, None, "missing key must return None");
    }

    let total = total_start.elapsed();
    (per_read, total)
}

fn summarize(label: &str, table_count: usize, per_read: &[Duration], total: Duration) {
    let mut sorted: Vec<Duration> = per_read.to_vec();
    sorted.sort_unstable();
    let n = sorted.len();
    let median = sorted[n / 2];
    let p95 = sorted[(n * 95) / 100];
    let min = sorted[0];
    let max = sorted[n - 1];
    let mean_ns = total.as_nanos() / n as u128;
    println!(
        "[TASK-135] {label} table_count={table_count} reads={n} total_us={} mean_ns={mean_ns} median_ns={} p95_ns={} min_ns={} max_ns={}",
        total.as_micros(),
        median.as_nanos(),
        p95.as_nanos(),
        min.as_nanos(),
        max.as_nanos(),
    );
}

#[test]
fn native_lsm_point_read_study() {
    let dir = TempDir::new("study");
    let (mut db, oracle, build_time, dataset_bytes) = build_dataset(&dir);

    println!(
        "[TASK-135] dataset keys={KEY_COUNT} bytes={dataset_bytes} build_ms={} tables_after_build={}",
        build_time.as_millis(),
        db.table_count()
    );

    let sequence = read_sequence(READS_PER_LEVEL);
    let missing = missing_keys();

    // Level 1: multiple tables, uncompacted.
    let tables_before = db.table_count();
    assert!(tables_before >= 2, "expected multiple tables, got {tables_before}");
    let (per_read, total) = measure_level(&db, &oracle, &sequence, &missing);
    summarize("multi_table", tables_before, &per_read, total);

    // Level 2: compacted to a single table.
    db.compact().expect("compact");
    let tables_after = db.table_count();
    assert_eq!(tables_after, 1, "expected one table after compaction");
    let (per_read, total) = measure_level(&db, &oracle, &sequence, &missing);
    summarize("compacted", tables_after, &per_read, total);

    // Level 3: reopen from disk and re-verify reads against the oracle.
    db.close().expect("close");
    drop(db);
    let db = Db::open(&dir.0, SyncPolicy::Never).expect("reopen");
    let tables_reopened = db.table_count();
    assert_eq!(tables_reopened, 1, "expected one table after reopen");
    let (per_read, total) = measure_level(&db, &oracle, &sequence, &missing);
    summarize("reopened", tables_reopened, &per_read, total);

    // Final oracle sweep: every key must still read back correctly.
    for (k, v) in &oracle {
        assert_eq!(db.try_get(k).expect("final try_get").as_ref(), Some(v));
    }
    for k in &missing {
        assert_eq!(db.try_get(k).expect("final missing try_get"), None);
    }
}
