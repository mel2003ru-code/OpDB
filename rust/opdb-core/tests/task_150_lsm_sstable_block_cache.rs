//! TASK-150: opt-in decoded-block cache for LSM SSTables.
//!
//! Exercises only public APIs: `write_sstable`, `SsTable::open`, `get`,
//! `iter_all`, `configure_block_cache` and `block_cache_stats`.

use opdb_core::lsm::sstable::{write_sstable, Entry, SsTable};
use opdb_core::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

/// A unique temporary directory that is removed on drop.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let n = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
        let mut path = std::env::temp_dir();
        path.push(format!("opdb-task150-{}-{}-{}", tag, std::process::id(), n));
        fs::create_dir_all(&path).expect("create temp dir");
        TempDir { path }
    }

    fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Deterministic dataset: 8 hot keys plus enough filler keys that the table
/// spans many blocks (each block targets ~4096 bytes).
fn dataset() -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    for i in 0..8u32 {
        let key = format!("hot-{:03}", i).into_bytes();
        let value = vec![b'v'; 64];
        entries.push((key, Some(value)));
    }
    for i in 0..400u32 {
        let key = format!("filler-{:04}", i).into_bytes();
        let value = vec![b'f'; 96];
        entries.push((key, Some(value)));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

fn hot_keys() -> Vec<Vec<u8>> {
    (0..8u32).map(|i| format!("hot-{:03}", i).into_bytes()).collect()
}

fn write_table(dir: &TempDir, name: &str, entries: &[Entry]) -> PathBuf {
    let path = dir.join(name);
    write_sstable(&path, entries).expect("write sstable");
    path
}

/// Runs the same lookup workload against a table and returns the observed
/// results plus the cache stats.
fn run_gets(table: &SsTable, keys: &[Vec<u8>], rounds: usize) -> (Vec<Option<Option<Vec<u8>>>>, (u64, u64)) {
    let mut out = Vec::with_capacity(keys.len() * rounds);
    for _ in 0..rounds {
        for key in keys {
            out.push(table.get(key).expect("get must succeed"));
        }
    }
    (out, table.block_cache_stats())
}

/// Flips one byte inside the first data block of the file (offset 0 is the
/// start of block 0, whose bytes are covered by its trailing CRC).
fn corrupt_first_block(path: &Path) {
    let mut bytes = fs::read(path).expect("read sstable bytes");
    assert!(bytes.len() > 16, "sstable must have data blocks");
    bytes[0] ^= 0xFF;
    fs::write(path, &bytes).expect("write corrupted sstable");
}

#[test]
fn disabled_cache_repeats_identical_results_and_errors() {
    let dir = TempDir::new("disabled");
    let entries = dataset();
    let path = write_table(&dir, "t.sst", &entries);

    let table = SsTable::open(&path).expect("open");
    assert_eq!(table.block_cache_stats(), (0, 0), "default cache is disabled");

    let keys = hot_keys();
    let (first, stats_first) = run_gets(&table, &keys, 4);
    let (second, stats_second) = run_gets(&table, &keys, 4);
    assert_eq!(first, second, "repeated gets must be identical");
    assert_eq!(stats_first, (0, 0), "disabled cache records no hits/misses");
    assert_eq!(stats_second, (0, 0), "disabled cache records no hits/misses");
    for (i, key) in keys.iter().enumerate() {
        assert_eq!(first[i], Some(Some(vec![b'v'; 64])), "hot key {:?} value", key);
    }

    // Corrupt block 0 and confirm the same error is returned on every call.
    corrupt_first_block(&path);
    let broken = SsTable::open(&path).expect("open still validates footer/index only");
    let first_key = &entries[0].0;
    let err1 = broken.get(first_key).expect_err("corrupted block must fail");
    let err2 = broken.get(first_key).expect_err("corrupted block must fail again");
    assert!(matches!(err1, Error::Corrupt { .. }), "expected Corrupt, got {:?}", err1);
    assert!(matches!(err2, Error::Corrupt { .. }), "expected Corrupt, got {:?}", err2);
    assert_eq!(format!("{:?}", err1), format!("{:?}", err2), "same error on repeat");
    assert_eq!(broken.block_cache_stats(), (0, 0));
}

#[test]
fn hot_block_cache_serves_repeated_gets_without_rereading() {
    let dir = TempDir::new("hot");
    let entries = dataset();
    let path = write_table(&dir, "t.sst", &entries);
    let keys = hot_keys();

    let uncached = SsTable::open(&path).expect("open uncached");
    let (baseline, _) = run_gets(&uncached, &keys, 1000);

    let mut cached = SsTable::open(&path).expect("open cached");
    // Budget comfortably covers the hot blocks (8 keys, 64-byte values).
    cached.configure_block_cache(64 * 1024).expect("configure cache");
    let (cached_results, (hits, misses)) = run_gets(&cached, &keys, 1000);

    assert_eq!(cached_results, baseline, "cached results must match uncached run");
    assert!(hits > 0, "expected cache hits, got {}", hits);
    // The 8 hot keys live in at most 8 distinct blocks.
    assert!(misses <= 8, "misses {} must be bounded by distinct hot blocks", misses);
    assert_eq!(hits + misses, 8 * 1000, "every get is a hit or a miss");
}

#[test]
fn small_budget_eviction_matches_uncached_results() {
    let dir = TempDir::new("evict");
    let entries = dataset();
    let path = write_table(&dir, "t.sst", &entries);

    let uncached = SsTable::open(&path).expect("open uncached");
    let baseline_all = uncached.iter_all().expect("iter_all uncached");
    let keys = hot_keys();
    let (baseline_gets, _) = run_gets(&uncached, &keys, 50);

    let mut cached = SsTable::open(&path).expect("open cached");
    // Far smaller than the table: forces eviction while scanning and getting.
    cached.configure_block_cache(512).expect("configure cache");

    let cached_all = cached.iter_all().expect("iter_all cached");
    assert_eq!(cached_all, baseline_all, "evicted scan must match uncached scan");

    // Reset counters so the get workload is measured on its own.
    cached.configure_block_cache(512).expect("reconfigure cache");
    let (cached_gets, (hits, misses)) = run_gets(&cached, &keys, 50);
    assert_eq!(cached_gets, baseline_gets, "evicted gets must match uncached gets");
    assert_eq!(hits + misses, 8 * 50, "every get is a hit or a miss");
    assert!(misses > 0, "a tiny budget must still miss sometimes");
}

#[test]
fn corrupted_block_is_never_served_from_cache() {
    let dir = TempDir::new("corrupt");
    let entries = dataset();
    let path = write_table(&dir, "t.sst", &entries);
    let first_key = entries[0].0.clone();

    // Warm a cache on a healthy file, then corrupt the block on disk.
    let mut warm = SsTable::open(&path).expect("open warm");
    warm.configure_block_cache(64 * 1024).expect("configure cache");
    assert_eq!(warm.get(&first_key).expect("healthy get"), Some(entries[0].1.clone()));
    assert_eq!(warm.get(&first_key).expect("healthy get"), Some(entries[0].1.clone()));
    let (hits, _) = warm.block_cache_stats();
    assert!(hits > 0, "second lookup should hit the cache");

    corrupt_first_block(&path);

    // A fresh open with cache enabled must validate bytes and report Corrupt.
    let mut fresh = SsTable::open(&path).expect("open fresh");
    fresh.configure_block_cache(64 * 1024).expect("configure cache");
    let err = fresh.get(&first_key).expect_err("corrupted block must not be served");
    assert!(matches!(err, Error::Corrupt { .. }), "expected Corrupt, got {:?}", err);
    let (_, misses) = fresh.block_cache_stats();
    assert!(misses > 0, "the failed read must have been a cache miss");

    // The failed block must not have been admitted: a repeat still errors.
    let err2 = fresh.get(&first_key).expect_err("corrupted block still fails");
    assert!(matches!(err2, Error::Corrupt { .. }), "expected Corrupt, got {:?}", err2);
}
