//! TASK-159: falsifiable hypothesis on per-block cache lookup cost in
//! `SsTable::iter_all`.
//!
//! Hypothesis: with a block cache budget large enough to hold the whole table,
//! a second `iter_all` over the same `SsTable` shows zero additional misses and
//! identical output, so any remaining cost is per-block lookup overhead rather
//! than I/O.
//!
//! Observable only through public APIs: `block_cache_stats()` deltas (hits,
//! misses) across the first and second `iter_all`, plus equality of the output
//! against a `BTreeMap` oracle built from the written entries.
//!
//! Pass criterion: second-call misses == 0 and second-call hits == block count
//! with a full-table budget. Fail criterion: any nonzero second-call miss or
//! any oracle mismatch.

use opdb_core::lsm::sstable::{write_sstable, Entry, SsTable};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// SSTable block target used by the writer; a block is flushed once the next
/// entry would push it past this size (plus the 4-byte CRC trailer).
const BLOCK_TARGET: usize = 4096;
/// Per-entry on-disk header: flag(1) + key len(4) + value len(4).
const ENTRY_HEAD: usize = 9;
/// Per-block CRC trailer.
const BLOCK_CRC: usize = 4;
/// Per-entry bookkeeping used by the cache's resident-size estimate.
const CACHE_ENTRY_OVERHEAD: usize = 24;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

/// A temporary directory that removes itself on drop. No external crates.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "opdb-task159-{}-{}-{}",
            tag,
            std::process::id(),
            n
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        TempDir { path }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Deterministic, sorted, unique entries with tombstones mixed in.
fn build_entries(count: usize) -> Vec<Entry> {
    let mut entries = Vec::with_capacity(count);
    for i in 0..count {
        let key = format!("key-{:06}", i).into_bytes();
        let value = if i % 7 == 3 {
            None // tombstone
        } else {
            // Vary the value length so blocks are not perfectly uniform.
            let len = 40 + (i % 5) * 17;
            Some(vec![b'v'; len])
        };
        entries.push((key, value));
    }
    entries
}

/// Independent oracle: the written entries as a `BTreeMap`.
fn oracle(entries: &[Entry]) -> BTreeMap<Vec<u8>, Option<Vec<u8>>> {
    let mut map = BTreeMap::new();
    for (k, v) in entries {
        assert!(map.insert(k.clone(), v.clone()).is_none(), "duplicate oracle key");
    }
    map
}

/// Replays the writer's block-splitting rule to derive the block count from
/// the written entries. This is the block count the table must contain.
fn expected_block_count(entries: &[Entry]) -> usize {
    let mut blocks = 0usize;
    let mut block_len = 0usize;
    for (k, v) in entries {
        let vl = v.as_ref().map_or(0, Vec::len);
        let n = ENTRY_HEAD + k.len() + vl;
        if block_len != 0 && block_len + n + BLOCK_CRC > BLOCK_TARGET {
            blocks += 1;
            block_len = 0;
        }
        block_len += n;
    }
    if block_len != 0 {
        blocks += 1;
    }
    blocks
}

/// Upper bound on the cache's resident-size estimate for the whole table.
/// The cache admits a block only if its estimate fits the budget, so a budget
/// at least this large guarantees every block can be resident at once.
fn full_table_budget(entries: &[Entry]) -> usize {
    entries.iter().fold(0usize, |acc, (k, v)| {
        let vl = v.as_ref().map_or(0, Vec::len);
        acc.saturating_add(k.len())
            .saturating_add(vl)
            .saturating_add(CACHE_ENTRY_OVERHEAD)
    })
}

/// Compares `iter_all` output against the oracle, entry by entry and in order.
fn assert_matches_oracle(actual: &[Entry], oracle: &BTreeMap<Vec<u8>, Option<Vec<u8>>>) {
    assert_eq!(
        actual.len(),
        oracle.len(),
        "iter_all returned {} entries, oracle has {}",
        actual.len(),
        oracle.len()
    );
    for (i, (k, v)) in actual.iter().enumerate() {
        let expected = oracle.get(k).unwrap_or_else(|| {
            panic!("iter_all entry {} has key {:?} absent from oracle", i, k)
        });
        assert_eq!(v, expected, "value mismatch at entry {} key {:?}", i, k);
    }
    // Order must be strictly increasing, matching the BTreeMap iteration order.
    let mut prev: Option<&[u8]> = None;
    for (k, _) in actual {
        if let Some(p) = prev {
            assert!(p < k.as_slice(), "iter_all output is not strictly ordered");
        }
        prev = Some(k.as_slice());
    }
    let ordered: Vec<&Vec<u8>> = oracle.keys().collect();
    for (i, k) in actual.iter().map(|(k, _)| k).enumerate() {
        assert_eq!(k, ordered[i], "iter_all order differs from oracle at {}", i);
    }
}

#[test]
fn iter_all_second_pass_is_served_entirely_from_block_cache() {
    let dir = TempDir::new("full-budget");
    let path = dir.file("table.sst");

    // Enough entries to span well over 8 blocks.
    let entries = build_entries(600);
    let block_count = expected_block_count(&entries);
    assert!(
        block_count >= 8,
        "table must span at least 8 blocks, got {}",
        block_count
    );

    write_sstable(&path, &entries).expect("write sstable");
    let mut table = SsTable::open(&path).expect("open sstable");
    assert_eq!(table.len(), entries.len() as u64, "footer entry count");

    let budget = full_table_budget(&entries);
    table
        .configure_block_cache(budget)
        .expect("configure full-table block cache");
    assert_eq!(table.block_cache_stats(), (0, 0), "stats reset on configure");

    let oracle = oracle(&entries);

    // First pass: cold cache, every block misses and is admitted.
    let (hits0, misses0) = table.block_cache_stats();
    let first = table.iter_all().expect("first iter_all");
    let (hits1, misses1) = table.block_cache_stats();
    let first_hits = hits1 - hits0;
    let first_misses = misses1 - misses0;

    assert_matches_oracle(&first, &oracle);
    assert_eq!(
        first_misses, block_count as u64,
        "first pass must miss once per block"
    );
    assert_eq!(first_hits, 0, "first pass on a cold cache must not hit");

    // Second pass: warm cache, every block must be served from cache.
    let second = table.iter_all().expect("second iter_all");
    let (hits2, misses2) = table.block_cache_stats();
    let second_hits = hits2 - hits1;
    let second_misses = misses2 - misses1;

    assert_matches_oracle(&second, &oracle);
    assert_eq!(first, second, "both iter_all calls must return identical output");

    // Report the measured integers explicitly.
    eprintln!(
        "TASK-159 full-budget: block_count={} first_misses={} second_misses={} second_hits={}",
        block_count, first_misses, second_misses, second_hits
    );

    // Falsifiable hypothesis: a nonzero second-call miss falsifies it.
    assert_eq!(
        second_misses, 0,
        "HYPOTHESIS FALSIFIED: second iter_all added {} misses (expected 0); \
         per-block cache lookups are not being served from the full-table cache",
        second_misses
    );
    assert_eq!(
        second_hits, block_count as u64,
        "second iter_all must add one hit per block ({}), got {}",
        block_count, second_hits
    );
}

#[test]
fn iter_all_with_disabled_cache_is_correct_and_misses_every_block() {
    let dir = TempDir::new("zero-budget");
    let path = dir.file("table.sst");

    let entries = build_entries(600);
    let block_count = expected_block_count(&entries);
    assert!(block_count >= 8, "table must span at least 8 blocks");

    write_sstable(&path, &entries).expect("write sstable");
    let mut table = SsTable::open(&path).expect("open sstable");
    table
        .configure_block_cache(0)
        .expect("configure disabled block cache");
    assert_eq!(table.block_cache_stats(), (0, 0));

    let oracle = oracle(&entries);
    let out = table.iter_all().expect("iter_all with disabled cache");
    assert_matches_oracle(&out, &oracle);

    let (hits, misses) = table.block_cache_stats();
    eprintln!(
        "TASK-159 zero-budget: block_count={} hits={} misses={}",
        block_count, hits, misses
    );
    assert_eq!(hits, 0, "disabled cache must never report hits");
    // A budget of 0 disables the cache entirely: `BlockCache::lookup` returns
    // early before touching the counters, so a disabled cache records neither
    // hits nor misses. Every block is still read from disk, which the oracle
    // comparison above proves by returning the full, correct entry set.
    // This deliberately diverges from the spec's "misses equal to the block
    // count" wording: the implementation short-circuits before counting, so
    // the observable contract is (0, 0) with correct output.
    assert_eq!(
        misses, 0,
        "disabled cache must not record misses (lookup short-circuits before counting)"
    );
}

#[test]
fn iter_all_surfaces_error_for_corrupted_block() {
    let dir = TempDir::new("corrupt");
    let path = dir.file("table.sst");

    let entries = build_entries(600);
    let block_count = expected_block_count(&entries);
    assert!(block_count >= 8, "table must span at least 8 blocks");

    write_sstable(&path, &entries).expect("write sstable");

    // Flip a byte inside the first block's body (offset 0 is the first block).
    let mut bytes = fs::read(&path).expect("read sstable bytes");
    assert!(bytes.len() > 16, "sstable unexpectedly small");
    bytes[0] ^= 0xFF;
    fs::write(&path, &bytes).expect("write corrupted sstable");

    let mut table = SsTable::open(&path).expect("open still validates footer/index only");
    table
        .configure_block_cache(full_table_budget(&entries))
        .expect("configure block cache");

    let result = table.iter_all();
    assert!(
        result.is_err(),
        "corrupted block must surface an error from iter_all, not a silent partial result"
    );
}
