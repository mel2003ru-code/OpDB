//! TASK-176: configurable cache policy and budget on the disk page store.

use std::collections::BTreeMap;
use std::path::PathBuf;

use opdb_core::btree_disk::{CachePolicy, DiskPage, PageStore, PageStoreError};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let mut path = std::env::temp_dir();
        let unique = format!(
            "opdb176-{}-{}-{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock after epoch")
                .as_nanos()
        );
        path.push(unique);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn page(id: u64, generation: u64, key: &[u8], value: &[u8]) -> DiskPage {
    DiskPage {
        id,
        generation,
        entries: vec![(key.to_vec(), value.to_vec())],
        children: Vec::new(),
    }
}

fn store_with_pages(dir: &TempDir, name: &str, count: u64) -> (PageStore, Vec<u64>) {
    let mut store = PageStore::create(dir.file(name)).expect("create store");
    let mut ids = Vec::new();
    for i in 0..count {
        let id = store.allocate_page_id().expect("allocate id");
        let key = format!("key-{i:04}");
        let value = format!("value-{i:04}");
        store
            .append_page(&page(id, 1, key.as_bytes(), value.as_bytes()))
            .expect("append page");
        ids.push(id);
    }
    (store, ids)
}

#[test]
fn cache_config_tracks_each_configured_policy_and_budget() {
    let dir = TempDir::new("config");
    let (mut store, _ids) = store_with_pages(&dir, "config.opdb", 1);

    assert!(store.cache_config().is_empty(), "no policy configured yet");

    let slot = store.cache_stats().slot_bytes;
    assert!(slot > 0, "slot size must be nonzero");

    store
        .configure_cache(CachePolicy::Fifo, 3 * slot)
        .expect("configure fifo");
    assert_eq!(
        store.cache_config().get(&CachePolicy::Fifo),
        Some(&(3 * slot))
    );
    assert_eq!(store.cache_config().get(&CachePolicy::Lru), None);
    assert_eq!(store.cache_config().len(), 1);

    store
        .configure_cache(CachePolicy::Lru, 5 * slot)
        .expect("configure lru");
    assert_eq!(
        store.cache_config().get(&CachePolicy::Lru),
        Some(&(5 * slot))
    );
    assert_eq!(
        store.cache_config().get(&CachePolicy::Fifo),
        Some(&(3 * slot)),
        "earlier policy entry is retained"
    );
    assert_eq!(store.cache_config().len(), 2);

    // Reconfiguring the same policy replaces its budget in place.
    store
        .configure_cache(CachePolicy::Fifo, 7 * slot)
        .expect("reconfigure fifo");
    assert_eq!(
        store.cache_config().get(&CachePolicy::Fifo),
        Some(&(7 * slot))
    );
    assert_eq!(
        store.cache_config().get(&CachePolicy::Lru),
        Some(&(5 * slot))
    );
    assert_eq!(store.cache_config().len(), 2);

    // The accessor exposes the live map, ordered by policy.
    let expected: BTreeMap<CachePolicy, usize> = [
        (CachePolicy::Fifo, 7 * slot),
        (CachePolicy::Lru, 5 * slot),
    ]
    .into_iter()
    .collect();
    assert_eq!(store.cache_config(), &expected);
    let keys: Vec<CachePolicy> = store.cache_config().keys().copied().collect();
    assert_eq!(keys, vec![CachePolicy::Fifo, CachePolicy::Lru]);
}

#[test]
fn failed_configuration_preserves_cache_and_config_map() {
    let dir = TempDir::new("failure");
    let (mut store, ids) = store_with_pages(&dir, "failure.opdb", 2);
    let slot = store.cache_stats().slot_bytes;

    store
        .configure_cache(CachePolicy::Lru, 2 * slot)
        .expect("configure lru");
    for &id in &ids {
        store.read_page(id).expect("warm cache");
    }
    let before_stats = store.cache_stats();
    let before_config = store.cache_config().clone();
    assert_eq!(before_stats.cached_pages, 2);

    let too_large = 64 * 1024 * 1024 + 1;
    let err = store
        .configure_cache(CachePolicy::Fifo, too_large)
        .expect_err("budget above limit must be rejected");
    assert!(matches!(err, PageStoreError::Io(_)), "unexpected error: {err:?}");

    assert_eq!(store.cache_config(), &before_config);
    assert_eq!(store.cache_config().get(&CachePolicy::Fifo), None);
    assert_eq!(store.cache_stats(), before_stats);

    // The old cache is still usable after the rejected call.
    store.read_page(ids[0]).expect("cached read after failure");
    let after = store.cache_stats();
    assert_eq!(after.hits, before_stats.hits + 1);
    assert_eq!(after.misses, before_stats.misses);
}

#[test]
fn zero_budget_disables_allocation_and_is_recorded() {
    let dir = TempDir::new("zero");
    let (mut store, ids) = store_with_pages(&dir, "zero.opdb", 2);

    store
        .configure_cache(CachePolicy::Fifo, 0)
        .expect("zero budget is allowed");
    assert_eq!(store.cache_config().get(&CachePolicy::Fifo), Some(&0));

    let stats = store.cache_stats();
    assert_eq!(stats.budget_bytes, 0);
    assert_eq!(stats.capacity_pages, 0);
    assert_eq!(stats.allocated_bytes, 0);

    for _ in 0..2 {
        for &id in &ids {
            store.read_page(id).expect("read with disabled cache");
        }
    }
    let stats = store.cache_stats();
    assert_eq!(stats.cached_pages, 0);
    assert_eq!(stats.hits, 0);
    assert_eq!(stats.misses, 4);
    assert_eq!(stats.page_file_reads, 4);
}

#[test]
fn sequential_benchmark_records_miss_rate_delta_across_policies() {
    let dir = TempDir::new("bench");
    let page_count = 8u64;
    let (mut store, ids) = store_with_pages(&dir, "bench.opdb", page_count);
    let slot = store.cache_stats().slot_bytes;

    // Sequential scan over a working set larger than the cache: every pass
    // misses, so the miss rate is 1.0 regardless of policy.
    store
        .configure_cache(CachePolicy::Fifo, 2 * slot)
        .expect("configure fifo");
    let fifo_before = store.cache_stats();
    assert_eq!(fifo_before.miss_rate(), 0.0);
    assert_eq!(fifo_before.bytes_cached(), 0);
    for _ in 0..3 {
        for &id in &ids {
            store.read_page(id).expect("fifo scan read");
        }
    }
    let fifo_after = store.cache_stats();
    assert_eq!(fifo_after.misses, 3 * page_count);
    assert_eq!(fifo_after.hits, 0);
    assert_eq!(fifo_after.miss_rate(), 1.0);
    assert_eq!(fifo_after.bytes_cached(), 2 * slot);
    assert_eq!(fifo_after.cached_pages, 2);

    // Reconfigure to LRU with a budget that holds the whole working set.
    store
        .configure_cache(CachePolicy::Lru, page_count as usize * slot)
        .expect("configure lru");
    let lru_before = store.cache_stats();
    assert_eq!(lru_before.misses, 0, "configuration resets counters");
    assert_eq!(lru_before.hits, 0);
    assert_eq!(lru_before.bytes_cached(), 0);
    assert_eq!(lru_before.miss_rate(), 0.0);
    for _ in 0..3 {
        for &id in &ids {
            store.read_page(id).expect("lru scan read");
        }
    }
    let lru_after = store.cache_stats();
    assert_eq!(lru_after.misses, page_count, "only the first pass misses");
    assert_eq!(lru_after.hits, 2 * page_count);
    assert_eq!(lru_after.miss_rate(), 1.0 / 3.0);
    assert_eq!(lru_after.bytes_cached(), page_count as usize * slot);
    assert_eq!(lru_after.cached_pages, page_count as usize);

    let delta = fifo_after.miss_rate() - lru_after.miss_rate();
    assert!(delta > 0.0, "larger budget must lower the miss rate");
    assert!((delta - (2.0 / 3.0)).abs() < 1e-12, "delta was {delta}");

    // Shrinking the budget back down raises the miss rate again.
    store
        .configure_cache(CachePolicy::Lru, slot)
        .expect("shrink lru budget");
    let shrunk_before = store.cache_stats();
    assert_eq!(shrunk_before.bytes_cached(), 0);
    for _ in 0..3 {
        for &id in &ids {
            store.read_page(id).expect("shrunk scan read");
        }
    }
    let shrunk_after = store.cache_stats();
    assert_eq!(shrunk_after.misses, 3 * page_count);
    assert_eq!(shrunk_after.miss_rate(), 1.0);
    assert_eq!(shrunk_after.bytes_cached(), slot);
    assert!(shrunk_after.miss_rate() > lru_after.miss_rate());

    assert_eq!(store.cache_config().get(&CachePolicy::Fifo), Some(&(2 * slot)));
    assert_eq!(store.cache_config().get(&CachePolicy::Lru), Some(&slot));
}

#[test]
fn policy_switch_changes_eviction_order_without_rebuilding_store() {
    let dir = TempDir::new("policy");
    let (mut store, ids) = store_with_pages(&dir, "policy.opdb", 3);
    let slot = store.cache_stats().slot_bytes;

    // FIFO: a hit does not refresh recency, so the oldest page is evicted.
    store
        .configure_cache(CachePolicy::Fifo, 2 * slot)
        .expect("configure fifo");
    store.read_page(ids[0]).expect("read 0");
    store.read_page(ids[1]).expect("read 1");
    store.read_page(ids[0]).expect("hit 0");
    store.read_page(ids[2]).expect("read 2 evicts oldest");
    let fifo_stats = store.cache_stats();
    assert_eq!(fifo_stats.hits, 1);
    assert_eq!(fifo_stats.evictions, 1);
    assert_eq!(fifo_stats.cached_pages, 2);
    // Page 0 was evicted, so reading it again misses.
    store.read_page(ids[0]).expect("read 0 again");
    assert_eq!(store.cache_stats().misses, 4);

    // LRU: the hit on page 0 makes page 1 the eviction victim.
    store
        .configure_cache(CachePolicy::Lru, 2 * slot)
        .expect("configure lru");
    store.read_page(ids[0]).expect("read 0");
    store.read_page(ids[1]).expect("read 1");
    store.read_page(ids[0]).expect("hit 0 refreshes recency");
    store.read_page(ids[2]).expect("read 2 evicts least recent");
    let lru_stats = store.cache_stats();
    assert_eq!(lru_stats.hits, 1);
    assert_eq!(lru_stats.evictions, 1);
    // Page 0 is still cached, so this read hits.
    store.read_page(ids[0]).expect("read 0 again");
    let lru_after = store.cache_stats();
    assert_eq!(lru_after.hits, 2);
    assert_eq!(lru_after.misses, 3);
    assert!(lru_after.miss_rate() < fifo_stats.miss_rate());

    assert_eq!(store.cache_config().get(&CachePolicy::Fifo), Some(&(2 * slot)));
    assert_eq!(store.cache_config().get(&CachePolicy::Lru), Some(&(2 * slot)));
}
