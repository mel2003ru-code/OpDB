//! TASK-129: native persistent B-tree page-cache cost study.
//!
//! Hypothesis (recorded before running): on phase-changing point/range
//! workloads, a bounded adaptive rule that reconfigures the native page cache
//! between FIFO and LRU based on observed hit/miss behaviour will not beat the
//! best fixed policy once the cost of the decision and of reconfiguration is
//! charged to the adaptive arm. This is a native measurement on the real
//! `PersistentBTree`/`PageStore` code path, not the earlier R-RUST model.
//!
//! Controls: no cache (budget 0), fixed FIFO, fixed LRU, and one bounded
//! adaptive rule. Every policy is checked against an independent `BTreeMap`
//! oracle, including after reopen. Old pinned roots are preserved across
//! phases in a separate correctness check.

use opdb_core::btree_disk::{CachePolicy, PageCacheStats};
use opdb_core::btree_manifest::RootPublisher;
use opdb_core::btree_persistent::{Mutation, PersistentBTree};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

const SEEDS: [u64; 3] = [129, 130, 131];
const SIZES: [usize; 2] = [160, 1600];
const SAMPLES_PER_PHASE: usize = 48;
const CACHE_SLOTS: usize = 32;

struct Temp {
    dir: PathBuf,
}

impl Temp {
    fn new(tag: u64) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "opdb-task129-{}-{}",
            std::process::id(),
            tag
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    fn paths(&self) -> (PathBuf, PathBuf) {
        (self.dir.join("pages.bin"), self.dir.join("root.manifest"))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn key_for(index: usize) -> Vec<u8> {
    format!("k{:08}", index).into_bytes()
}

fn value_for(index: usize, seed: u64) -> Vec<u8> {
    let mut value = vec![0u8; 24];
    value[..8].copy_from_slice(&(index as u64).to_le_bytes());
    value[8..16].copy_from_slice(&seed.to_le_bytes());
    value[16..24].copy_from_slice(&((index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)).to_le_bytes());
    value
}

fn build(size: usize, seed: u64) -> (Temp, BTreeMap<Vec<u8>, Vec<u8>>) {
    let temp = Temp::new(seed * 1000 + size as u64);
    let (page_path, manifest_path) = temp.paths();
    let mut tree = PersistentBTree::create(&page_path, &manifest_path).unwrap();
    let mut model = BTreeMap::new();
    let mut ops = Vec::with_capacity(size);
    for index in 0..size {
        let key = key_for(index);
        let value = value_for(index, seed);
        model.insert(key.clone(), value.clone());
        ops.push(Mutation::Put(key, value));
    }
    tree.batch(&ops).unwrap();
    assert_eq!(tree.entries().unwrap(), rows(&model));
    drop(tree);
    (temp, model)
}

fn rows(model: &BTreeMap<Vec<u8>, Vec<u8>>) -> Vec<(Vec<u8>, Vec<u8>)> {
    model.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
}

fn lcg(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *state >> 33
}

fn point_keys(size: usize, seed: u64, count: usize) -> Vec<Vec<u8>> {
    let mut state = seed ^ 0xA5A5_0001;
    let mut keys = Vec::with_capacity(count);
    for _ in 0..count {
        let index = (lcg(&mut state) as usize) % size;
        keys.push(key_for(index));
    }
    keys
}

fn range_bounds(size: usize, seed: u64, count: usize) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut state = seed ^ 0x5A5A_0002;
    let mut bounds = Vec::with_capacity(count);
    for _ in 0..count {
        let start = (lcg(&mut state) as usize) % size;
        let span = 4 + (lcg(&mut state) as usize) % 24;
        let end = (start + span).min(size - 1);
        bounds.push((key_for(start), key_for(end)));
    }
    bounds
}

fn percentile(sorted: &[u128], p: usize) -> u128 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = (p * (sorted.len() - 1) + 99) / 100;
    sorted[rank.min(sorted.len() - 1)]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    None,
    Fifo,
    Lru,
    Adaptive,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::None => "none",
            Mode::Fifo => "fifo",
            Mode::Lru => "lru",
            Mode::Adaptive => "adaptive",
        }
    }
}

struct PhaseResult {
    elapsed_ns: u128,
    decision_ns: u128,
    stats: PageCacheStats,
    operations: usize,
    p50_ns: u128,
    p95_ns: u128,
    p99_ns: u128,
}

trait PhaseCacheStats {
    fn delta(&self, before: &Self) -> Self;
    fn plus(&self, other: &Self) -> Self;
}

impl PhaseCacheStats for PageCacheStats {
    fn delta(&self, before: &Self) -> Self {
        Self {
            hits: self.hits.saturating_sub(before.hits),
            misses: self.misses.saturating_sub(before.misses),
            evictions: self.evictions.saturating_sub(before.evictions),
            page_file_reads: self.page_file_reads.saturating_sub(before.page_file_reads),
            budget_bytes: self.budget_bytes,
            allocated_bytes: self.allocated_bytes,
            slot_bytes: self.slot_bytes,
            capacity_pages: self.capacity_pages,
            cached_pages: self.cached_pages,
        }
    }

    fn plus(&self, other: &Self) -> Self {
        Self {
            hits: self.hits.saturating_add(other.hits),
            misses: self.misses.saturating_add(other.misses),
            evictions: self.evictions.saturating_add(other.evictions),
            page_file_reads: self.page_file_reads.saturating_add(other.page_file_reads),
            budget_bytes: other.budget_bytes,
            allocated_bytes: other.allocated_bytes,
            slot_bytes: other.slot_bytes,
            capacity_pages: other.capacity_pages,
            cached_pages: other.cached_pages,
        }
    }
}

/// Bounded adaptive rule: at most one reconfiguration per phase, decided from
/// the observed hit/miss ratio of the first half of the current phase. The
/// native cache counters are cumulative until `configure_page_cache` replaces
/// the cache and resets them, so the phase baseline is captured at phase start
/// and the decision uses only the delta accumulated before the midpoint. The
/// decision and the reconfiguration are timed and charged to `decision_ns`.
///
/// Because reconfiguration resets the counters, the reported phase stats are
/// the sum of the pre-reset delta (baseline to reset) and the post-reset delta
/// (reset to phase end), covering hits, misses, evictions and page_file_reads.
/// Budget and allocation remain gauges taken at phase end.
fn run_point_phase(
    tree: &mut PersistentBTree,
    model: &BTreeMap<Vec<u8>, Vec<u8>>,
    keys: &[Vec<u8>],
    mode: Mode,
    budget: usize,
) -> PhaseResult {
    let mut decision_ns = 0u128;
    let mut times = Vec::with_capacity(keys.len());
    let baseline = tree.page_cache_stats();
    let mut pre_reset = PageCacheStats::default();
    let mut post_reset_baseline: Option<PageCacheStats> = None;
    let begin = Instant::now();
    let half = keys.len() / 2;
    for (index, key) in keys.iter().enumerate() {
        if mode == Mode::Adaptive && index == half {
            let decide = Instant::now();
            let stats = tree.page_cache_stats();
            pre_reset = stats.delta(&baseline);
            let total = pre_reset.hits + pre_reset.misses;
            let policy = if total > 0 && pre_reset.hits * 2 < total {
                CachePolicy::Lru
            } else {
                CachePolicy::Fifo
            };
            tree.configure_page_cache(policy, budget).unwrap();
            // Reconfiguration resets the native counters; capture the fresh
            // baseline so the post-reset delta is measured, not assumed zero.
            post_reset_baseline = Some(tree.page_cache_stats());
            decision_ns += decide.elapsed().as_nanos();
        }
        let op = Instant::now();
        let got = tree.get(key).unwrap();
        times.push(op.elapsed().as_nanos());
        assert_eq!(got, model.get(key).cloned());
    }
    let elapsed_ns = begin.elapsed().as_nanos();
    times.sort_unstable();
    let end = tree.page_cache_stats();
    let stats = if mode == Mode::Adaptive {
        let post = end.delta(&post_reset_baseline.expect("adaptive reconfiguration ran"));
        pre_reset.plus(&post)
    } else {
        end.delta(&baseline)
    };
    PhaseResult {
        elapsed_ns,
        decision_ns,
        stats,
        operations: keys.len(),
        p50_ns: percentile(&times, 50),
        p95_ns: percentile(&times, 95),
        p99_ns: percentile(&times, 99),
    }
}

fn run_range_phase(
    tree: &mut PersistentBTree,
    model: &BTreeMap<Vec<u8>, Vec<u8>>,
    bounds: &[(Vec<u8>, Vec<u8>)],
    mode: Mode,
    budget: usize,
) -> PhaseResult {
    let mut decision_ns = 0u128;
    let mut times = Vec::with_capacity(bounds.len());
    let baseline = tree.page_cache_stats();
    let mut pre_reset = PageCacheStats::default();
    let mut post_reset_baseline: Option<PageCacheStats> = None;
    let begin = Instant::now();
    let half = bounds.len() / 2;
    for (index, (lower, upper)) in bounds.iter().enumerate() {
        if mode == Mode::Adaptive && index == half {
            let decide = Instant::now();
            let stats = tree.page_cache_stats();
            pre_reset = stats.delta(&baseline);
            let total = pre_reset.hits + pre_reset.misses;
            let policy = if total > 0 && pre_reset.hits * 2 < total {
                CachePolicy::Lru
            } else {
                CachePolicy::Fifo
            };
            tree.configure_page_cache(policy, budget).unwrap();
            // Reconfiguration resets the native counters; capture the fresh
            // baseline so the post-reset delta is measured, not assumed zero.
            post_reset_baseline = Some(tree.page_cache_stats());
            decision_ns += decide.elapsed().as_nanos();
        }
        let op = Instant::now();
        let got = tree.range(Some(lower), Some(upper)).unwrap();
        times.push(op.elapsed().as_nanos());
        let expected: Vec<(Vec<u8>, Vec<u8>)> = model
            .range(lower.clone()..=upper.clone())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        assert_eq!(got, expected);
    }
    let elapsed_ns = begin.elapsed().as_nanos();
    times.sort_unstable();
    let end = tree.page_cache_stats();
    let stats = if mode == Mode::Adaptive {
        let post = end.delta(&post_reset_baseline.expect("adaptive reconfiguration ran"));
        pre_reset.plus(&post)
    } else {
        end.delta(&baseline)
    };
    PhaseResult {
        elapsed_ns,
        decision_ns,
        stats,
        operations: bounds.len(),
        p50_ns: percentile(&times, 50),
        p95_ns: percentile(&times, 95),
        p99_ns: percentile(&times, 99),
    }
}

fn configure(tree: &mut PersistentBTree, mode: Mode, budget: usize) {
    match mode {
        Mode::None => tree.configure_page_cache(CachePolicy::Fifo, 0).unwrap(),
        Mode::Fifo => tree.configure_page_cache(CachePolicy::Fifo, budget).unwrap(),
        Mode::Lru => tree.configure_page_cache(CachePolicy::Lru, budget).unwrap(),
        Mode::Adaptive => tree.configure_page_cache(CachePolicy::Fifo, budget).unwrap(),
    }
}

#[test]
fn task_129_native_cache_cost_study() {
    let mut json_rows: Vec<String> = Vec::new();
    for &size in &SIZES {
        for &seed in &SEEDS {
            let (temp, model) = build(size, seed);
            let (page_path, manifest_path) = temp.paths();
            let point_keys = point_keys(size, seed, SAMPLES_PER_PHASE);
            let range_bounds = range_bounds(size, seed, SAMPLES_PER_PHASE);
            for mode in [Mode::None, Mode::Fifo, Mode::Lru, Mode::Adaptive] {
                let mut tree = PersistentBTree::open(&page_path, &manifest_path).unwrap();
                let slot = tree.page_cache_stats().slot_bytes;
                let budget = if mode == Mode::None { 0 } else { CACHE_SLOTS * slot };
                configure(&mut tree, mode, budget);
                assert_eq!(tree.page_cache_stats().budget_bytes, budget);

                let point = run_point_phase(&mut tree, &model, &point_keys, mode, budget);
                assert!(point.stats.allocated_bytes <= budget);
                if mode == Mode::None {
                    assert_eq!(point.stats.hits, 0);
                }
                json_rows.push(row_json(size, seed, mode, "point", &point, budget));

                let range = run_range_phase(&mut tree, &model, &range_bounds, mode, budget);
                assert!(range.stats.allocated_bytes <= budget);
                if mode == Mode::None {
                    assert_eq!(range.stats.hits, 0);
                }
                json_rows.push(row_json(size, seed, mode, "range", &range, budget));

                assert_eq!(tree.entries().unwrap(), rows(&model));
                drop(tree);
                let mut reopened = PersistentBTree::open(&page_path, &manifest_path).unwrap();
                assert_eq!(reopened.entries().unwrap(), rows(&model));
                assert_eq!(reopened.page_cache_stats().allocated_bytes, 0);
            }
        }
    }
    assert_eq!(json_rows.len(), SIZES.len() * SEEDS.len() * 4 * 2);
    println!("TASK_129_JSON={{\"seed_set\":[129,130,131],\"sizes\":[160,1600],\"samples\":[{}]}}", json_rows.join(","));
}

fn row_json(
    size: usize,
    seed: u64,
    mode: Mode,
    phase: &str,
    result: &PhaseResult,
    budget: usize,
) -> String {
    format!(
        "{{\"size\":{size},\"seed\":{seed},\"mode\":\"{}\",\"phase\":\"{phase}\",\"elapsed_ns\":{},\"decision_ns\":{},\"hits\":{},\"misses\":{},\"evictions\":{},\"page_file_reads\":{},\"allocated_bytes\":{},\"budget_bytes\":{budget},\"operations\":{},\"p50_ns\":{},\"p95_ns\":{},\"p99_ns\":{},\"verified\":true}}",
        mode.name(),
        result.elapsed_ns,
        result.decision_ns,
        result.stats.hits,
        result.stats.misses,
        result.stats.evictions,
        result.stats.page_file_reads,
        result.stats.allocated_bytes,
        result.operations,
        result.p50_ns,
        result.p95_ns,
        result.p99_ns,
    )
}

/// Separate correctness check: old pinned roots stay readable across phases
/// while the writer advances the manifest, and reopen still matches the oracle.
///
/// The page file has a single lifetime writer lock, so the pinned snapshot is
/// taken from the writer's own publisher (via `snapshot`) rather than from a
/// second `RootPublisher::open` on the same files, which would return `Busy`.
#[test]
fn task_129_pinned_roots_survive_phase_changes_and_reopen() {
    use opdb_core::btree_disk::DiskPage;
    use opdb_core::btree_manifest::PinnedRoot;

    let temp = Temp::new(129_999);
    let (page_path, manifest_path) = temp.paths();
    let mut publisher = RootPublisher::create(&page_path, &manifest_path).unwrap();

    let mut model = BTreeMap::new();
    for index in 0..64usize {
        model.insert(key_for(index), value_for(index, 129));
    }
    let first_root_id = publisher.allocate_page_id().unwrap();
    let first_entries: Vec<(Vec<u8>, Vec<u8>)> = model
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let first_page = DiskPage {
        id: first_root_id,
        generation: 1,
        entries: first_entries,
        children: Vec::new(),
    };
    let first_manifest = publisher.publish(&[first_page], first_root_id).unwrap();
    let pinned_root: PinnedRoot = publisher.snapshot(1 << 20).unwrap();
    assert_eq!(pinned_root.root(), first_manifest);

    // Distinct read phases: each phase publishes a new page with its own
    // model, snapshots it, and retains every prior snapshot with its matching
    // immutable BTreeMap. The original pinned root stays untouched. Every
    // phase keeps the original 64 keys and only updates existing keys, so the
    // DiskPage always fits the 4096-byte page limit.
    let mut phase_model = model.clone();
    let mut phase_roots: Vec<(PinnedRoot, BTreeMap<Vec<u8>, Vec<u8>>)> = Vec::new();
    for phase in 0..3usize {
        let start = phase * 8usize;
        for index in start..start + 8usize {
            phase_model.insert(key_for(index), value_for(index, 131 + phase as u64));
        }
        let phase_root_id = publisher.allocate_page_id().unwrap();
        let phase_entries: Vec<(Vec<u8>, Vec<u8>)> = phase_model
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let phase_page = DiskPage {
            id: phase_root_id,
            generation: 2 + phase as u64,
            entries: phase_entries,
            children: Vec::new(),
        };
        let phase_manifest = publisher.publish(&[phase_page], phase_root_id).unwrap();
        let phase_snapshot = publisher.snapshot(1 << 20).unwrap();
        assert_eq!(phase_snapshot.root(), phase_manifest);
        phase_roots.push((phase_snapshot, phase_model.clone()));
    }

    let mut second_model = phase_model.clone();
    for index in 24..64usize {
        second_model.insert(key_for(index), value_for(index, 130));
    }
    let second_root_id = publisher.allocate_page_id().unwrap();
    let second_entries: Vec<(Vec<u8>, Vec<u8>)> = second_model
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let second_page = DiskPage {
        id: second_root_id,
        generation: 5,
        entries: second_entries,
        children: Vec::new(),
    };
    let second_manifest = publisher.publish(&[second_page], second_root_id).unwrap();
    assert_eq!(publisher.root(), Some(second_manifest));

    // Each retained pinned root still matches its own independent oracle.
    for (root, expected_model) in &phase_roots {
        let mut entries = Vec::new();
        let mut stack = vec![root.root().root_id];
        while let Some(id) = stack.pop() {
            let page = root.read_page(id).unwrap();
            if page.children.is_empty() {
                entries.extend(page.entries);
            } else {
                for child in page.children.iter().rev() {
                    stack.push(*child);
                }
                entries.extend(page.entries);
            }
        }
        entries.sort();
        let mut expected: Vec<(Vec<u8>, Vec<u8>)> = expected_model
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        expected.sort();
        assert_eq!(entries, expected);
    }

    let mut pinned_entries = Vec::new();
    let mut stack = vec![pinned_root.root().root_id];
    while let Some(id) = stack.pop() {
        let page = pinned_root.read_page(id).unwrap();
        if page.children.is_empty() {
            pinned_entries.extend(page.entries);
        } else {
            for child in page.children.iter().rev() {
                stack.push(*child);
            }
            pinned_entries.extend(page.entries);
        }
    }
    pinned_entries.sort();
    let mut expected_first: Vec<(Vec<u8>, Vec<u8>)> = model
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    expected_first.sort();
    assert_eq!(pinned_entries, expected_first);

    let second_snapshot = publisher.snapshot(1 << 20).unwrap();
    let mut second_entries = Vec::new();
    let mut stack = vec![second_snapshot.root().root_id];
    while let Some(id) = stack.pop() {
        let page = second_snapshot.read_page(id).unwrap();
        if page.children.is_empty() {
            second_entries.extend(page.entries);
        } else {
            for child in page.children.iter().rev() {
                stack.push(*child);
            }
            second_entries.extend(page.entries);
        }
    }
    second_entries.sort();
    let mut expected_second: Vec<(Vec<u8>, Vec<u8>)> = second_model
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    expected_second.sort();
    assert_eq!(second_entries, expected_second);

    drop(second_snapshot);
    drop(phase_roots);
    drop(pinned_root);
    drop(publisher);

    let mut reopened = PersistentBTree::open(&page_path, &manifest_path).unwrap();
    assert_eq!(reopened.entries().unwrap(), rows(&second_model));
    assert_eq!(reopened.get(&key_for(23)).unwrap(), second_model.get(&key_for(23)).cloned());
    assert_eq!(reopened.get(&key_for(24)).unwrap(), second_model.get(&key_for(24)).cloned());
    assert_eq!(reopened.get(&key_for(63)).unwrap(), second_model.get(&key_for(63)).cloned());
    assert_eq!(reopened.get(&key_for(64)).unwrap(), None);
}
