//! TASK-113: B-tree page cache with a working set substantially larger than
//! the configured cache. Alternates a hot key set with a full scan and
//! mutations under FIFO, LRU and disabled cache, checking every result
//! against an independent BTreeMap oracle. No timing claims.

use opdb_core::btree_disk::CachePolicy;
use opdb_core::btree_persistent::{Mutation, PersistentBTree};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let unique = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "opdb-task113-{}-{}-{}",
            label,
            std::process::id(),
            unique
        ));
        fs::create_dir_all(&path).expect("create temporary directory");
        Self { path }
    }

    fn page_path(&self) -> PathBuf {
        self.path.join("pages.opdb")
    }

    fn manifest_path(&self) -> PathBuf {
        self.path.join("manifest.opdb")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Deterministic key/value generators so the working set is reproducible.
fn key(index: usize) -> Vec<u8> {
    format!("key-{:06}", index).into_bytes()
}

fn value(index: usize, revision: usize) -> Vec<u8> {
    format!("value-{:06}-rev-{:04}", index, revision).into_bytes()
}

/// Working set size: far more records than the cache can hold pages for.
const RECORDS: usize = 600;
/// Hot keys touched repeatedly between scans and mutations.
const HOT_KEYS: usize = 24;
/// Cache budget in pages; the working set spans many more pages than this.
const CACHE_PAGES: usize = 4;

fn oracle_entries(oracle: &BTreeMap<Vec<u8>, Vec<u8>>) -> Vec<(Vec<u8>, Vec<u8>)> {
    oracle
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

fn assert_matches_oracle(db: &mut PersistentBTree, oracle: &BTreeMap<Vec<u8>, Vec<u8>>) {
    let entries = db.entries().expect("entries");
    assert_eq!(entries, oracle_entries(oracle), "full scan must match oracle");

    // Point lookups for every key, plus a key that is never present.
    for (k, v) in oracle.iter() {
        assert_eq!(db.get(k).expect("get"), Some(v.clone()));
    }
    assert_eq!(db.get(b"key-999999").expect("get missing"), None);

    // Ordered range scans over several windows must match the oracle.
    let windows: [(Option<Vec<u8>>, Option<Vec<u8>>); 4] = [
        (None, None),
        (Some(key(100)), Some(key(199))),
        (Some(key(250)), Some(key(250))),
        (Some(key(500)), None),
    ];
    for (lower, upper) in windows {
        let expected: Vec<(Vec<u8>, Vec<u8>)> = oracle
            .iter()
            .filter(|(k, _)| {
                lower.as_deref().is_none_or(|lo| k.as_slice() >= lo)
                    && upper.as_deref().is_none_or(|hi| k.as_slice() <= hi)
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let actual = db
            .range(lower.as_deref(), upper.as_deref())
            .expect("range");
        assert_eq!(actual, expected, "range scan must match oracle");
    }
}

fn run_policy(policy: Option<CachePolicy>, label: &str) {
    let dir = TempDir::new(label);
    let page_path = dir.page_path();
    let manifest_path = dir.manifest_path();

    let mut db = PersistentBTree::create(&page_path, &manifest_path).expect("create");
    let mut oracle: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();

    // Configure the cache (or disable it) before any reads. A disabled cache
    // is configured with a zero budget, so it reserves no slots and reports
    // zero budget and zero capacity.
    let slot_bytes = db.page_cache_stats().slot_bytes;
    assert!(slot_bytes > 0, "slot size must be reported");
    let budget = match policy {
        Some(_) => CACHE_PAGES * slot_bytes,
        None => 0,
    };
    let expected_capacity = match policy {
        Some(_) => CACHE_PAGES,
        None => 0,
    };
    match policy {
        Some(policy) => db
            .configure_page_cache(policy, budget)
            .expect("configure cache"),
        None => db
            .configure_page_cache(CachePolicy::Fifo, 0)
            .expect("disable cache"),
    }

    // Initial population: one batch of inserts, mirrored in the oracle.
    let mut ops = Vec::with_capacity(RECORDS);
    for index in 0..RECORDS {
        let k = key(index);
        let v = value(index, 0);
        oracle.insert(k.clone(), v.clone());
        ops.push(Mutation::Put(k, v));
    }
    let committed = db.batch(&ops).expect("initial batch");
    assert_eq!(committed, oracle.len());

    // The working set must be substantially larger than the cache budget.
    // A disabled cache reserves no slots, so its capacity is zero and its
    // reported allocation is zero; an enabled cache reserves exactly the
    // configured number of slots.
    let stats = db.page_cache_stats();
    assert_eq!(stats.budget_bytes, budget);
    assert_eq!(stats.capacity_pages, expected_capacity);
    assert!(
        stats.allocated_bytes <= budget,
        "cache allocation must stay within budget"
    );
    assert!(
        stats.allocated_bytes == stats.capacity_pages * stats.slot_bytes,
        "reported allocation must match reserved slots"
    );

    // Alternate hot key set, full scan and mutations several rounds.
    for round in 1..=4usize {
        // Hot key set: repeated point lookups on a small subset.
        for hot in 0..HOT_KEYS {
            let index = (hot * 7 + round * 3) % RECORDS;
            let k = key(index);
            let expected = oracle.get(&k).cloned();
            assert_eq!(db.get(&k).expect("hot get"), expected);
        }

        // Full scan: touches every page in the tree.
        let scanned = db.entries().expect("scan");
        assert_eq!(scanned, oracle_entries(&oracle));

        // Mutations: overwrite some existing keys, insert new ones, delete some.
        let mut ops = Vec::new();
        for step in 0..12usize {
            let index = (round * 37 + step * 11) % RECORDS;
            let k = key(index);
            let v = value(index, round);
            oracle.insert(k.clone(), v.clone());
            ops.push(Mutation::Put(k, v));
        }
        for step in 0..4usize {
            let index = RECORDS + round * 10 + step;
            let k = key(index);
            let v = value(index, round);
            oracle.insert(k.clone(), v.clone());
            ops.push(Mutation::Put(k, v));
        }
        for step in 0..6usize {
            let index = (round * 53 + step * 17) % RECORDS;
            let k = key(index);
            oracle.remove(&k);
            ops.push(Mutation::Delete(k));
        }
        let committed = db.batch(&ops).expect("mutation batch");
        assert_eq!(committed, oracle.len());

        // Verify the whole state after each mutation round.
        assert_matches_oracle(&mut db, &oracle);

        // Bounded allocation must hold after every round.
        let stats = db.page_cache_stats();
        assert_eq!(stats.budget_bytes, budget);
        assert_eq!(stats.capacity_pages, expected_capacity);
        assert!(
            stats.allocated_bytes <= budget,
            "cache allocation must stay within budget after round {round}"
        );
        assert!(
            stats.cached_pages <= stats.capacity_pages,
            "cached pages must not exceed capacity"
        );
        assert!(
            stats.allocated_bytes == stats.capacity_pages * stats.slot_bytes,
            "reported allocation must match reserved slots"
        );
    }

    // Final stats: real evictions must be exposed when the cache is enabled,
    // and the disabled cache must never allocate or evict.
    let stats = db.page_cache_stats();
    match policy {
        Some(_) => {
            assert!(
                stats.misses > 0,
                "enabled cache must record misses for a larger working set"
            );
            assert!(
                stats.page_file_reads > 0,
                "enabled cache must record page file reads"
            );
            assert!(
                stats.evictions > 0,
                "working set larger than cache must produce real evictions"
            );
            assert!(
                stats.hits > 0,
                "repeated hot key lookups must produce cache hits"
            );
        }
        None => {
            assert_eq!(stats.capacity_pages, 0, "disabled cache has no slots");
            assert_eq!(stats.allocated_bytes, 0, "disabled cache allocates nothing");
            assert_eq!(stats.cached_pages, 0, "disabled cache holds nothing");
            assert_eq!(stats.evictions, 0, "disabled cache never evicts");
            assert_eq!(stats.hits, 0, "disabled cache never hits");
            assert!(
                stats.page_file_reads > 0,
                "disabled cache still reads pages from the file"
            );
        }
    }

    // Reopen and verify the persisted data against the oracle.
    drop(db);
    let mut reopened = PersistentBTree::open(&page_path, &manifest_path).expect("reopen");
    assert_matches_oracle(&mut reopened, &oracle);

    // Reopen with the same cache policy and verify again after a scan.
    match policy {
        Some(policy) => reopened
            .configure_page_cache(policy, budget)
            .expect("reconfigure after reopen"),
        None => reopened
            .configure_page_cache(CachePolicy::Fifo, 0)
            .expect("disable cache after reopen"),
    }
    assert_matches_oracle(&mut reopened, &oracle);
    let reopened_stats = reopened.page_cache_stats();
    assert_eq!(reopened_stats.budget_bytes, budget);
    assert_eq!(reopened_stats.capacity_pages, expected_capacity);
    assert!(
        reopened_stats.allocated_bytes <= budget,
        "reopened cache allocation must stay within budget"
    );
}

#[test]
fn fifo_cache_working_set_larger_than_cache() {
    run_policy(Some(CachePolicy::Fifo), "fifo");
}

#[test]
fn lru_cache_working_set_larger_than_cache() {
    run_policy(Some(CachePolicy::Lru), "lru");
}

#[test]
fn disabled_cache_working_set_larger_than_cache() {
    run_policy(None, "disabled");
}
