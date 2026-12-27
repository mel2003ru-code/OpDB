//! TASK-164: falsifiable hypothesis on the redundant pre-write point lookup
//! in `PersistentBTree::put`.
//!
//! `put(key, value)` calls `self.get(&key)` to return the previous value and
//! then `batch(&[Mutation::Put(..)])`, which re-walks the tree. `delete`
//! likewise pre-reads. This test measures the observable page-cache cost of
//! those operations on a tree of depth >= 2 using only public APIs.
//!
//! The hypothesis is: for a fresh-key put on a depth >= 2 tree, the pre-read
//! accounts for a bounded, observable share of page reads and wall time, so a
//! single-descent put would reduce both. The test records the measured cost
//! in a `BTreeMap<String, u64>` keyed by scenario name. If the pre-read adds
//! no measurable page reads beyond the single mutation descent, the
//! hypothesis is rejected and the test still passes on the invariants.

use opdb_core::btree_disk::{CachePolicy, PageCacheStats};
use opdb_core::btree_persistent::{PersistentBTree, PersistentError};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// A unique temporary directory per test process, removed on drop.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let mut path = std::env::temp_dir();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_nanos();
        path.push(format!(
            "opdb-task164-{}-{}-{}",
            tag,
            std::process::id(),
            nanos
        ));
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn page_path(&self) -> PathBuf {
        self.path.join("pages.btree")
    }

    fn manifest_path(&self) -> PathBuf {
        self.path.join("manifest.bin")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Deterministic key of fixed width so page layout is predictable.
fn key(index: usize) -> Vec<u8> {
    format!("key-{:06}", index).into_bytes()
}

/// Deterministic value of fixed width.
fn value(index: usize) -> Vec<u8> {
    format!("value-{:06}-payload", index).into_bytes()
}

/// Delta of the observable page-cache counters between two snapshots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct StatsDelta {
    hits: u64,
    misses: u64,
    page_file_reads: u64,
    evictions: u64,
}

impl StatsDelta {
    fn between(before: PageCacheStats, after: PageCacheStats) -> Self {
        Self {
            hits: after.hits.saturating_sub(before.hits),
            misses: after.misses.saturating_sub(before.misses),
            page_file_reads: after
                .page_file_reads
                .saturating_sub(before.page_file_reads),
            evictions: after.evictions.saturating_sub(before.evictions),
        }
    }

    /// Total page reads observed by the cache layer.
    fn total_reads(&self) -> u64 {
        self.misses.saturating_add(self.page_file_reads)
    }
}

/// Build a tree with enough keys to reach depth >= 2 and return the number of
/// keys inserted. Depth is verified by the caller via `range_with_page_count`.
fn build_depth_two_tree(tree: &mut PersistentBTree, count: usize) {
    for i in 0..count {
        let old = tree.put(key(i), value(i)).expect("put during build");
        assert!(old.is_none(), "fresh key {i} must not have a previous value");
    }
}

/// Verify the tree has depth >= 2 by checking that a full-range scan visits
/// more pages than a single point lookup on the same tree.
fn assert_depth_at_least_two(tree: &mut PersistentBTree, count: usize) {
    let (rows, pages) = tree
        .range_with_page_count(None, None)
        .expect("full range scan");
    assert_eq!(rows.len(), count, "full scan must return every key");
    assert!(
        pages >= 3,
        "expected a depth >= 2 tree (>= 3 pages visited), got {pages} pages"
    );

    // A point lookup on a depth >= 2 tree must visit at least 2 pages.
    let (point_rows, point_pages) = tree
        .range_with_page_count(Some(&key(count / 2)), Some(&key(count / 2)))
        .expect("point range scan");
    assert_eq!(point_rows.len(), 1, "point range must return exactly one row");
    assert!(
        point_pages >= 2,
        "point lookup on a depth >= 2 tree must visit >= 2 pages, got {point_pages}"
    );
}

/// Measure one scenario: snapshot stats, run the closure, snapshot again.
fn measure<F>(
    tree: &mut PersistentBTree,
    scenario: &str,
    recorded: &mut BTreeMap<String, u64>,
    f: F,
) -> StatsDelta
where
    F: FnOnce(&mut PersistentBTree),
{
    let before = tree.page_cache_stats();
    f(tree);
    let after = tree.page_cache_stats();
    let delta = StatsDelta::between(before, after);
    recorded.insert(format!("{scenario}.hits"), delta.hits);
    recorded.insert(format!("{scenario}.misses"), delta.misses);
    recorded.insert(
        format!("{scenario}.page_file_reads"),
        delta.page_file_reads,
    );
    recorded.insert(format!("{scenario}.evictions"), delta.evictions);
    recorded.insert(format!("{scenario}.total_reads"), delta.total_reads());
    delta
}

/// Run the full measurement and invariant suite for one cache configuration.
fn run_scenario(
    tag: &str,
    policy: CachePolicy,
    budget_bytes: usize,
    count: usize,
    recorded: &mut BTreeMap<String, u64>,
) {
    let dir = TempDir::new(tag);
    let page_path = dir.page_path();
    let manifest_path = dir.manifest_path();

    let mut tree = PersistentBTree::create(&page_path, &manifest_path).expect("create tree");
    tree.configure_page_cache(policy, budget_bytes)
        .expect("configure page cache");

    build_depth_two_tree(&mut tree, count);
    assert_depth_at_least_two(&mut tree, count);

    // Reconfigure to reset counters before measuring, so build cost is not
    // attributed to the measured operations.
    tree.configure_page_cache(policy, budget_bytes)
        .expect("reconfigure page cache");

    // ------------------------------------------------------------------
    // Scenario 1: fresh-key put on a depth >= 2 tree.
    // ------------------------------------------------------------------
    let fresh_index = count + 1;
    let fresh_key = key(fresh_index);
    let fresh_value = value(fresh_index);
    let gen_before = tree.generation();

    let fresh_delta = measure(&mut tree, "fresh_key_put", recorded, |tree| {
        let old = tree.put(fresh_key.clone(), fresh_value.clone()).expect("fresh put");
        assert!(old.is_none(), "fresh-key put must return None");
    });

    assert_eq!(
        tree.generation(),
        gen_before + 1,
        "fresh-key put must increment generation by exactly 1"
    );
    recorded.insert(
        "fresh_key_put.generation_delta".to_string(),
        tree.generation() - gen_before,
    );

    // entries() and range_with_page_count() must reflect the new value.
    let entries = tree.entries().expect("entries after fresh put");
    assert_eq!(entries.len(), count + 1, "entries must include the fresh key");
    assert!(
        entries.iter().any(|(k, v)| k == &fresh_key && v == &fresh_value),
        "entries must contain the fresh key with its new value"
    );
    let (range_rows, _) = tree
        .range_with_page_count(Some(&fresh_key), Some(&fresh_key))
        .expect("range after fresh put");
    assert_eq!(range_rows.len(), 1, "range must return the fresh key");
    assert_eq!(range_rows[0].1, fresh_value, "range must return the new value");

    // ------------------------------------------------------------------
    // Scenario 2: overwrite put of an existing key.
    // ------------------------------------------------------------------
    let overwrite_index = count / 2;
    let overwrite_key = key(overwrite_index);
    let old_value = value(overwrite_index);
    let new_value = format!("overwritten-{:06}", overwrite_index).into_bytes();
    let gen_before = tree.generation();

    let overwrite_delta = measure(&mut tree, "overwrite_put", recorded, |tree| {
        let old = tree
            .put(overwrite_key.clone(), new_value.clone())
            .expect("overwrite put");
        assert_eq!(
            old,
            Some(old_value.clone()),
            "overwrite put must return the previous value"
        );
    });

    assert_eq!(
        tree.generation(),
        gen_before + 1,
        "overwrite put must increment generation by exactly 1"
    );
    recorded.insert(
        "overwrite_put.generation_delta".to_string(),
        tree.generation() - gen_before,
    );

    let entries = tree.entries().expect("entries after overwrite");
    assert_eq!(entries.len(), count + 1, "overwrite must not change entry count");
    assert!(
        entries
            .iter()
            .any(|(k, v)| k == &overwrite_key && v == &new_value),
        "entries must reflect the overwritten value"
    );
    let (range_rows, _) = tree
        .range_with_page_count(Some(&overwrite_key), Some(&overwrite_key))
        .expect("range after overwrite");
    assert_eq!(range_rows.len(), 1, "range must return the overwritten key");
    assert_eq!(range_rows[0].1, new_value, "range must return the new value");

    // ------------------------------------------------------------------
    // Scenario 3: delete of an existing key.
    // ------------------------------------------------------------------
    let delete_index = count / 3;
    let delete_key = key(delete_index);
    let delete_value = value(delete_index);
    let gen_before = tree.generation();

    let delete_delta = measure(&mut tree, "delete", recorded, |tree| {
        let old = tree.delete(&delete_key).expect("delete existing key");
        assert_eq!(
            old,
            Some(delete_value.clone()),
            "delete must return the previous value"
        );
    });

    assert_eq!(
        tree.generation(),
        gen_before + 1,
        "delete must increment generation by exactly 1"
    );
    recorded.insert(
        "delete.generation_delta".to_string(),
        tree.generation() - gen_before,
    );

    let entries = tree.entries().expect("entries after delete");
    assert_eq!(entries.len(), count, "delete must remove exactly one entry");
    assert!(
        !entries.iter().any(|(k, _)| k == &delete_key),
        "entries must not contain the deleted key"
    );
    let (range_rows, _) = tree
        .range_with_page_count(Some(&delete_key), Some(&delete_key))
        .expect("range after delete");
    assert!(range_rows.is_empty(), "range must not return the deleted key");

    // ------------------------------------------------------------------
    // Failure case: unknown key delete returns None and does not bump
    // generation.
    // ------------------------------------------------------------------
    let unknown_key = key(count + 10_000);
    let gen_before = tree.generation();
    let entries_before = tree.entries().expect("entries before unknown delete");
    let (_, pages_before) = tree
        .range_with_page_count(None, None)
        .expect("range before unknown delete");

    let unknown_result = tree.delete(&unknown_key).expect("unknown delete must not error");
    assert!(
        unknown_result.is_none(),
        "unknown key delete must return None"
    );
    assert_eq!(
        tree.generation(),
        gen_before,
        "unknown key delete must not bump generation"
    );
    let entries_after = tree.entries().expect("entries after unknown delete");
    assert_eq!(
        entries_after, entries_before,
        "unknown key delete must not change entries"
    );
    let (_, pages_after) = tree
        .range_with_page_count(None, None)
        .expect("range after unknown delete");
    assert_eq!(
        pages_after, pages_before,
        "unknown key delete must not change page counts"
    );

    // ------------------------------------------------------------------
    // Failure case: oversized key/value returns an error with no state
    // change.
    // ------------------------------------------------------------------
    let oversized_key = vec![b'k'; 4096];
    let oversized_value = vec![b'v'; 4096];
    let gen_before = tree.generation();
    let entries_before = tree.entries().expect("entries before oversized put");
    let (_, pages_before) = tree
        .range_with_page_count(None, None)
        .expect("range before oversized put");

    let oversized_result = tree.put(oversized_key, oversized_value);
    assert!(
        matches!(oversized_result, Err(PersistentError::RecordTooLarge)),
        "oversized put must return RecordTooLarge, got {oversized_result:?}"
    );
    assert_eq!(
        tree.generation(),
        gen_before,
        "failed put must not bump generation"
    );
    let entries_after = tree.entries().expect("entries after oversized put");
    assert_eq!(
        entries_after, entries_before,
        "failed put must not change entries"
    );
    let (_, pages_after) = tree
        .range_with_page_count(None, None)
        .expect("range after oversized put");
    assert_eq!(
        pages_after, pages_before,
        "failed put must not change page counts"
    );

    // ------------------------------------------------------------------
    // Coarse wall-clock ratio: put vs a single get on the same key.
    // ------------------------------------------------------------------
    let probe_key = key(count / 2);
    let iterations = 64u32;

    let get_start = Instant::now();
    for _ in 0..iterations {
        let found = tree.get(&probe_key).expect("probe get");
        assert!(found.is_some(), "probe key must exist");
    }
    let get_elapsed = get_start.elapsed();

    // Measure a fresh-key put repeatedly on distinct keys so each put is a
    // fresh insert (the expensive path that includes the pre-read).
    let put_start = Instant::now();
    for i in 0..iterations {
        let k = key(count + 100 + i as usize);
        let v = value(count + 100 + i as usize);
        let old = tree.put(k, v).expect("timed fresh put");
        assert!(old.is_none(), "timed fresh put must return None");
    }
    let put_elapsed = put_start.elapsed();

    let get_nanos = get_elapsed.as_nanos().max(1);
    let put_nanos = put_elapsed.as_nanos();
    // Coarse ratio scaled by 1000 to keep integer precision.
    let ratio_milli = (put_nanos.saturating_mul(1000)) / get_nanos;
    recorded.insert("wall_clock.get_nanos".to_string(), get_nanos as u64);
    recorded.insert("wall_clock.put_nanos".to_string(), put_nanos as u64);
    recorded.insert("wall_clock.put_to_get_ratio_milli".to_string(), ratio_milli as u64);

    // The ratio is coarse evidence only; assert it is finite and positive.
    assert!(
        put_elapsed > Duration::ZERO,
        "put timing must be positive"
    );

    // ------------------------------------------------------------------
    // Hypothesis evaluation: fresh-key put must show strictly more page
    // reads than a single point get on the same tree. If equal, the
    // hypothesis is rejected and the test still passes on the invariants.
    // ------------------------------------------------------------------
    let get_before = tree.page_cache_stats();
    let found = tree.get(&probe_key).expect("hypothesis probe get");
    assert!(found.is_some(), "hypothesis probe key must exist");
    let get_after = tree.page_cache_stats();
    let get_delta = StatsDelta::between(get_before, get_after);

    recorded.insert("hypothesis.point_get_total_reads".to_string(), get_delta.total_reads());
    recorded.insert(
        "hypothesis.fresh_key_put_total_reads".to_string(),
        fresh_delta.total_reads(),
    );

    // The hypothesis is supported iff fresh-key put shows strictly more page
    // reads than one point get. Equal reads rejects the hypothesis; either
    // outcome is acceptable for this bounded experiment.
    let hypothesis_supported = fresh_delta.total_reads() > get_delta.total_reads();
    recorded.insert(
        "hypothesis.supported".to_string(),
        u64::from(hypothesis_supported),
    );

    // Record the overwrite and delete deltas for completeness.
    recorded.insert(
        "overwrite_put.total_reads".to_string(),
        overwrite_delta.total_reads(),
    );
    recorded.insert("delete.total_reads".to_string(), delete_delta.total_reads());

    // Sanity: every measured operation must have observed at least one page
    // read or hit, otherwise the measurement is not meaningful.
    assert!(
        fresh_delta.total_reads() > 0 || fresh_delta.hits > 0,
        "fresh-key put must observe page cache activity"
    );
    assert!(
        overwrite_delta.total_reads() > 0 || overwrite_delta.hits > 0,
        "overwrite put must observe page cache activity"
    );
    assert!(
        delete_delta.total_reads() > 0 || delete_delta.hits > 0,
        "delete must observe page cache activity"
    );

    // Reopen the tree and verify the committed state survives.
    // Entry accounting: `count` built keys, +1 fresh put, overwrite of an
    // existing key (0), delete of one existing key (-1) leaves `count`
    // entries, then `iterations` fresh puts add `iterations` entries.
    drop(tree);
    let mut reopened = PersistentBTree::open(&page_path, &manifest_path).expect("reopen tree");
    let reopened_entries = reopened.entries().expect("entries after reopen");
    assert_eq!(
        reopened_entries.len(),
        count + iterations as usize,
        "reopened tree must contain all committed entries"
    );
    assert!(
        reopened_entries
            .iter()
            .any(|(k, v)| k == &fresh_key && v == &fresh_value),
        "reopened tree must contain the fresh key"
    );
    assert!(
        reopened_entries
            .iter()
            .any(|(k, v)| k == &overwrite_key && v == &new_value),
        "reopened tree must contain the overwritten value"
    );
    assert!(
        !reopened_entries.iter().any(|(k, _)| k == &delete_key),
        "reopened tree must not contain the deleted key"
    );
}

#[test]
fn task_164_persistent_btree_put_lookup_hypothesis() {
    // Enough fixed-width keys to force depth >= 2 (a leaf holds at most 8
    // entries, and a depth-1 tree holds at most 8*9+8 = 80 keys).
    let count = 200usize;

    let mut recorded: BTreeMap<String, u64> = BTreeMap::new();

    // Cache disabled (zero budget).
    run_scenario("cache_disabled", CachePolicy::Fifo, 0, count, &mut recorded);

    // Small cache: room for a handful of pages, far fewer than the tree has.
    let slot_bytes = std::mem::size_of::<[u8; 4096]>() + std::mem::size_of::<u64>();
    let small_budget = slot_bytes * 4;
    run_scenario(
        "small_cache_fifo",
        CachePolicy::Fifo,
        small_budget,
        count,
        &mut recorded,
    );
    run_scenario(
        "small_cache_lru",
        CachePolicy::Lru,
        small_budget,
        count,
        &mut recorded,
    );

    // The recorded map is the falsifiable evidence artifact. Assert it is
    // populated for every required scenario so the measurement cannot be
    // silently skipped.
    for scenario in [
        "fresh_key_put",
        "overwrite_put",
        "delete",
    ] {
        for metric in ["hits", "misses", "page_file_reads", "total_reads"] {
            let key = format!("{scenario}.{metric}");
            assert!(
                recorded.contains_key(&key),
                "recorded evidence must contain {key}"
            );
        }
    }
    assert!(
        recorded.contains_key("hypothesis.supported"),
        "recorded evidence must contain the hypothesis verdict"
    );
    assert!(
        recorded.contains_key("wall_clock.put_to_get_ratio_milli"),
        "recorded evidence must contain the coarse wall-clock ratio"
    );
}
