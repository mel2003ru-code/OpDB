//! TASK-115: multiple pinned B-tree roots under distinct cache budgets.
//!
//! Each pinned root is compared against its own independent BTreeMap oracle
//! while new pages are published and older roots are still read. Future pages
//! must stay inaccessible, and the page-file ownership lock must be retained
//! until the last clone of a pinned root drops.
//!
//! Note: `RootPublisher::snapshot(index_budget_bytes)` sizes the frozen page
//! index, not the page cache. A disabled page cache is configured separately
//! through `configure_page_cache(policy, 0)`; the index budget must still be
//! large enough for the pages present when the snapshot is taken.
//!
//! Note: `RootPublisher::open` acquires the manifest owner lock first, so a
//! still-held publisher or pinned clone surfaces as `ManifestError::Busy`
//! (not `Pages(PageStoreError::Busy)`).

#![cfg(unix)]

use opdb_core::btree_disk::{CachePolicy, DiskPage, PageStoreError, PAGE_SIZE};
use opdb_core::btree_manifest::{ManifestError, PinnedRoot, RootManifest, RootPublisher};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NONCE: AtomicU64 = AtomicU64::new(0);

/// Self-cleaning temporary directory; no external crates or files.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let nonce = NONCE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "opdb-task115-{}-{}-{}",
            label,
            std::process::id(),
            nonce
        ));
        fs::create_dir_all(&path).expect("create temporary directory");
        Self { path }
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

fn pages_path(dir: &TempDir) -> PathBuf {
    dir.path().join("pages.opdb")
}

fn manifest_path(dir: &TempDir) -> PathBuf {
    dir.path().join("root.manifest")
}

/// One published generation: the root page plus the leaf pages it points at.
struct Generation {
    root_id: u64,
    pages: Vec<DiskPage>,
    oracle: BTreeMap<Vec<u8>, Vec<u8>>,
}

/// Build a two-level tree: one root page whose children are leaf pages.
///
/// Every non-root leaf must contain at least one entry so that the recovery
/// verifier does not reject it as an "empty non-root leaf". For trees with
/// more than one entry the root holds exactly one promoted separator and
/// there are exactly two nonempty children. For empty or single-entry trees
/// the root is the only page (a leaf with no children).
fn build_generation(
    publisher: &mut RootPublisher,
    generation: u64,
    entries: &BTreeMap<Vec<u8>, Vec<u8>>,
) -> Generation {
    let mut pages = Vec::new();
    let all: Vec<(&Vec<u8>, &Vec<u8>)> = entries.iter().collect();

    // Empty or single-entry tree: a single root leaf, no children.
    if all.len() <= 1 {
        let root_id = publisher.allocate_page_id().expect("allocate root id");
        let leaf_entries: Vec<(Vec<u8>, Vec<u8>)> = all
            .iter()
            .map(|(k, v)| ((*k).clone(), (*v).clone()))
            .collect();
        pages.push(DiskPage {
            id: root_id,
            generation,
            entries: leaf_entries,
            children: Vec::new(),
        });
        return Generation {
            root_id,
            pages,
            oracle: entries.clone(),
        };
    }

    // Two-level tree: split sorted records at the midpoint so that both
    // children are nonempty. The first record of the right child is promoted
    // into the root as a separator; promoted keys do not appear in children.
    let mid = all.len() / 2;
    let (left_slice, right_slice) = all.split_at(mid);

    let (sep_entry, right_leaf_slice) = right_slice
        .split_first()
        .expect("right slice must be nonempty for multi-entry tree");

    let left_id = publisher.allocate_page_id().expect("allocate left leaf id");
    let left_entries: Vec<(Vec<u8>, Vec<u8>)> = left_slice
        .iter()
        .map(|(k, v)| ((*k).clone(), (*v).clone()))
        .collect();
    pages.push(DiskPage {
        id: left_id,
        generation,
        entries: left_entries,
        children: Vec::new(),
    });

    let right_id = publisher.allocate_page_id().expect("allocate right leaf id");
    let right_entries: Vec<(Vec<u8>, Vec<u8>)> = right_leaf_slice
        .iter()
        .map(|(k, v)| ((*k).clone(), (*v).clone()))
        .collect();
    pages.push(DiskPage {
        id: right_id,
        generation,
        entries: right_entries,
        children: Vec::new(),
    });

    let root_id = publisher.allocate_page_id().expect("allocate root id");
    let separators = vec![(sep_entry.0.clone(), sep_entry.1.clone())];
    pages.push(DiskPage {
        id: root_id,
        generation,
        entries: separators,
        children: vec![left_id, right_id],
    });

    Generation {
        root_id,
        pages,
        oracle: entries.clone(),
    }
}

/// Read a whole tree through a pinned root and compare it to the oracle.
/// Also checks that every page reachable from the root belongs to the pinned
/// generation and that the root page itself matches the pinned manifest.
fn read_tree(root: &PinnedRoot, oracle: &BTreeMap<Vec<u8>, Vec<u8>>) {
    let manifest = root.root();
    let root_page = root.read_page(manifest.root_id).expect("read root page");
    assert_eq!(root_page.id, manifest.root_id);
    assert_eq!(root_page.generation, manifest.generation);

    let mut observed: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    if root_page.children.is_empty() {
        for (k, v) in &root_page.entries {
            assert!(observed.insert(k.clone(), v.clone()).is_none());
        }
    } else {
        assert_eq!(root_page.children.len(), root_page.entries.len() + 1);
        // Internal entries are real records and must not also appear in leaves.
        for (k, v) in &root_page.entries {
            assert!(observed.insert(k.clone(), v.clone()).is_none());
        }
        for (index, child_id) in root_page.children.iter().enumerate() {
            let leaf = root.read_page(*child_id).expect("read leaf page");
            assert_eq!(leaf.id, *child_id);
            assert!(leaf.generation <= manifest.generation);
            assert!(leaf.children.is_empty());
            // Every non-root leaf must have at least one entry.
            assert!(
                !leaf.entries.is_empty(),
                "non-root leaf must not be empty"
            );
            for (k, v) in &leaf.entries {
                assert!(observed.insert(k.clone(), v.clone()).is_none());
                if index > 0 {
                    let lower = &root_page.entries[index - 1].0;
                    assert!(k > lower, "leaf key must be above its lower separator");
                }
                if index < root_page.entries.len() {
                    let upper = &root_page.entries[index].0;
                    assert!(k < upper, "leaf key must be below its upper separator");
                }
            }
        }
    }
    assert_eq!(&observed, oracle, "pinned root must match its own oracle");
}

fn key(i: usize) -> Vec<u8> {
    format!("key-{:04}", i).into_bytes()
}

fn value(generation: u64, i: usize) -> Vec<u8> {
    format!("gen-{}-value-{:04}", generation, i).into_bytes()
}

fn entries_for(generation: u64, count: usize) -> BTreeMap<Vec<u8>, Vec<u8>> {
    let mut map = BTreeMap::new();
    for i in 0..count {
        map.insert(key(i), value(generation, i));
    }
    map
}

/// Publish a generation and return its manifest plus the page IDs it used.
fn publish_generation(
    publisher: &mut RootPublisher,
    generation: u64,
    entries: &BTreeMap<Vec<u8>, Vec<u8>>,
) -> (RootManifest, Vec<u64>) {
    let built = build_generation(publisher, generation, entries);
    let ids: Vec<u64> = built.pages.iter().map(|p| p.id).collect();
    let manifest = publisher
        .publish(&built.pages, built.root_id)
        .expect("publish generation");
    assert_eq!(manifest.generation, generation);
    assert_eq!(manifest.root_id, built.root_id);
    (manifest, ids)
}

/// A bounded index budget that comfortably covers the frozen page index for
/// the small page files used in these tests (well under the 64 MiB limit).
/// Each page ID costs 16 bytes in the index; 64 KiB covers up to 4096 pages.
fn index_budget() -> usize {
    64 * 1024
}

#[test]
fn multiple_pinned_roots_with_distinct_cache_budgets() {
    let dir = TempDir::new("budgets");
    let page_path = pages_path(&dir);
    let manifest_path = manifest_path(&dir);

    let mut publisher = RootPublisher::create(&page_path, &manifest_path).expect("create publisher");
    assert!(publisher.root().is_none());

    // Generation 1: a small tree.
    let oracle1 = entries_for(1, 6);
    let (manifest1, ids1) = publish_generation(&mut publisher, 1, &oracle1);
    assert_eq!(publisher.root(), Some(manifest1));

    // Pin generation 1 with a disabled page cache (zero cache budget).
    publisher
        .configure_page_cache(CachePolicy::Fifo, 0)
        .expect("configure disabled page cache");
    let stats = publisher.page_cache_stats();
    assert_eq!(stats.budget_bytes, 0);
    assert_eq!(stats.capacity_pages, 0);
    assert_eq!(stats.allocated_bytes, 0);
    let slot_bytes = stats.slot_bytes;
    assert!(slot_bytes >= PAGE_SIZE, "slot must hold a full page");

    let pinned1 = publisher
        .snapshot(index_budget())
        .expect("snapshot with disabled page cache");
    assert_eq!(pinned1.root(), manifest1);

    // Generation 2: a larger tree, published while generation 1 is pinned.
    let oracle2 = entries_for(2, 14);
    let (manifest2, ids2) = publish_generation(&mut publisher, 2, &oracle2);
    assert_eq!(publisher.root(), Some(manifest2));

    // Pin generation 2 with a small page cache budget that fits only a few pages.
    let small_budget = slot_bytes * 2;
    publisher
        .configure_page_cache(CachePolicy::Lru, small_budget)
        .expect("configure small page cache");
    let stats = publisher.page_cache_stats();
    assert_eq!(stats.budget_bytes, small_budget);
    assert!(stats.capacity_pages >= 2);
    assert!(stats.allocated_bytes <= small_budget);

    let pinned2 = publisher
        .snapshot(index_budget())
        .expect("snapshot with small page cache budget");
    assert_eq!(pinned2.root(), manifest2);

    // Generation 3: another tree, published while both earlier roots are pinned.
    let oracle3 = entries_for(3, 9);
    let (manifest3, ids3) = publish_generation(&mut publisher, 3, &oracle3);
    assert_eq!(publisher.root(), Some(manifest3));

    // Pin generation 3 with a larger page cache budget.
    let large_budget = slot_bytes * 8;
    publisher
        .configure_page_cache(CachePolicy::Fifo, large_budget)
        .expect("configure large page cache");
    let stats = publisher.page_cache_stats();
    assert_eq!(stats.budget_bytes, large_budget);
    assert!(stats.capacity_pages >= 8);
    assert!(stats.allocated_bytes <= large_budget);

    let pinned3 = publisher
        .snapshot(index_budget())
        .expect("snapshot with larger page cache budget");
    assert_eq!(pinned3.root(), manifest3);

    // Every pinned root still reads its own generation and matches its oracle.
    read_tree(&pinned1, &oracle1);
    read_tree(&pinned2, &oracle2);
    read_tree(&pinned3, &oracle3);

    // Re-read to exercise repeated reads under the distinct budgets.
    for _ in 0..3 {
        read_tree(&pinned1, &oracle1);
        read_tree(&pinned2, &oracle2);
        read_tree(&pinned3, &oracle3);
    }

    // Future pages must remain inaccessible from older pinned roots.
    for future_id in ids2.iter().chain(ids3.iter()) {
        assert!(
            matches!(pinned1.read_page(*future_id), Err(ManifestError::Pages(PageStoreError::UnknownPageId(id))) if id == *future_id),
            "generation 1 must not see future page {future_id}"
        );
    }
    for future_id in ids3.iter() {
        assert!(
            matches!(pinned2.read_page(*future_id), Err(ManifestError::Pages(PageStoreError::UnknownPageId(id))) if id == *future_id),
            "generation 2 must not see future page {future_id}"
        );
    }

    // Older pages remain readable from newer roots: the frozen index of a
    // newer snapshot includes every page published before it, and the public
    // contract only rejects pages newer than the pinned generation (or a
    // mismatched generation for the pinned root ID itself).
    assert!(pinned3.read_page(ids1[0]).is_ok());
    assert!(pinned3.read_page(manifest1.root_id).is_ok());
    assert!(pinned2.read_page(manifest1.root_id).is_ok());

    // The publisher's own cache configuration is independent of pinned roots.
    publisher
        .configure_page_cache(CachePolicy::Fifo, small_budget)
        .expect("configure publisher cache");
    let stats = publisher.page_cache_stats();
    assert_eq!(stats.budget_bytes, small_budget);
    assert!(stats.capacity_pages >= 2);
    assert!(stats.allocated_bytes <= small_budget);

    // Pinned roots keep working after the publisher cache is reconfigured.
    read_tree(&pinned1, &oracle1);
    read_tree(&pinned2, &oracle2);
    read_tree(&pinned3, &oracle3);

    // Ownership is retained until the last clone drops.
    let clone1 = pinned1.clone();
    let clone2 = pinned2.clone();
    drop(pinned1);
    drop(pinned2);
    drop(pinned3);
    // Clones still hold the page-file lock, so a second writer cannot open it.
    // `open` acquires the manifest owner lock first, so the busy signal is
    // `ManifestError::Busy`.
    assert!(matches!(
        RootPublisher::open(&page_path, &manifest_path),
        Err(ManifestError::Busy)
    ));
    // The clones still read their own generations.
    read_tree(&clone1, &oracle1);
    read_tree(&clone2, &oracle2);
    drop(clone1);
    // One clone remains, so the lock is still held.
    assert!(matches!(
        RootPublisher::open(&page_path, &manifest_path),
        Err(ManifestError::Busy)
    ));
    drop(clone2);

    // The publisher itself still owns the lock until it drops.
    assert!(matches!(
        RootPublisher::open(&page_path, &manifest_path),
        Err(ManifestError::Busy)
    ));
    drop(publisher);

    // After the last owner drops, the publisher can be reopened.
    let (reopened, rows) =
        RootPublisher::open_with_row_count(&page_path, &manifest_path).expect("reopen publisher");
    assert_eq!(reopened.root(), Some(manifest3));
    assert_eq!(rows, oracle3.len());

    // Reopened publisher can pin the latest root and still read it correctly.
    let mut reopened = reopened;
    let pinned_after_reopen = reopened
        .snapshot(index_budget())
        .expect("snapshot after reopen");
    assert_eq!(pinned_after_reopen.root(), manifest3);
    read_tree(&pinned_after_reopen, &oracle3);
    drop(pinned_after_reopen);
    drop(reopened);
}

#[test]
fn disabled_and_small_caches_do_not_change_pinned_results() {
    let dir = TempDir::new("disabled");
    let page_path = pages_path(&dir);
    let manifest_path = manifest_path(&dir);

    let mut publisher = RootPublisher::create(&page_path, &manifest_path).expect("create publisher");

    let oracle1 = entries_for(1, 5);
    let (manifest1, _) = publish_generation(&mut publisher, 1, &oracle1);

    // Disabled page cache: zero budget and a sub-slot budget both allocate nothing.
    let slot_bytes = publisher.page_cache_stats().slot_bytes;
    assert!(slot_bytes > 0);

    publisher
        .configure_page_cache(CachePolicy::Fifo, 0)
        .expect("configure zero page cache");
    let stats = publisher.page_cache_stats();
    assert_eq!(stats.budget_bytes, 0);
    assert_eq!(stats.capacity_pages, 0);
    assert_eq!(stats.allocated_bytes, 0);
    let disabled = publisher
        .snapshot(index_budget())
        .expect("zero page cache snapshot");
    assert_eq!(disabled.root(), manifest1);

    publisher
        .configure_page_cache(CachePolicy::Lru, slot_bytes - 1)
        .expect("configure sub-slot page cache");
    let stats = publisher.page_cache_stats();
    assert_eq!(stats.budget_bytes, slot_bytes - 1);
    assert_eq!(stats.capacity_pages, 0);
    assert_eq!(stats.allocated_bytes, 0);
    let sub_slot = publisher
        .snapshot(index_budget())
        .expect("sub-slot page cache snapshot");
    assert_eq!(sub_slot.root(), manifest1);

    let oracle2 = entries_for(2, 11);
    let (manifest2, _) = publish_generation(&mut publisher, 2, &oracle2);

    // One-slot page cache: every read of a different page evicts the previous one.
    publisher
        .configure_page_cache(CachePolicy::Fifo, slot_bytes)
        .expect("configure one-slot page cache");
    let stats = publisher.page_cache_stats();
    assert_eq!(stats.budget_bytes, slot_bytes);
    assert_eq!(stats.capacity_pages, 1);
    assert!(stats.allocated_bytes <= slot_bytes);
    let one_slot = publisher
        .snapshot(index_budget())
        .expect("one-slot page cache snapshot");
    assert_eq!(one_slot.root(), manifest2);

    // Two-slot page cache: enough for a root plus one leaf at a time.
    publisher
        .configure_page_cache(CachePolicy::Lru, slot_bytes * 2)
        .expect("configure two-slot page cache");
    let stats = publisher.page_cache_stats();
    assert_eq!(stats.budget_bytes, slot_bytes * 2);
    assert_eq!(stats.capacity_pages, 2);
    assert!(stats.allocated_bytes <= slot_bytes * 2);
    let two_slot = publisher
        .snapshot(index_budget())
        .expect("two-slot page cache snapshot");
    assert_eq!(two_slot.root(), manifest2);

    read_tree(&disabled, &oracle1);
    read_tree(&sub_slot, &oracle1);
    read_tree(&one_slot, &oracle2);
    read_tree(&two_slot, &oracle2);

    // Repeated reads under tiny budgets stay correct.
    for _ in 0..4 {
        read_tree(&disabled, &oracle1);
        read_tree(&one_slot, &oracle2);
        read_tree(&two_slot, &oracle2);
    }

    // A budget above the supported maximum is rejected without disturbing
    // existing pinned roots.
    let too_large = 64 * 1024 * 1024 + 1;
    assert!(matches!(
        publisher.snapshot(too_large),
        Err(ManifestError::Pages(PageStoreError::Io(_)))
    ));
    read_tree(&disabled, &oracle1);
    read_tree(&one_slot, &oracle2);

    drop(disabled);
    drop(sub_slot);
    drop(one_slot);
    drop(two_slot);
    drop(publisher);

    // Reopen and confirm the latest root is still the committed one.
    let reopened = RootPublisher::open(&page_path, &manifest_path).expect("reopen");
    assert_eq!(reopened.root(), Some(manifest2));
    drop(reopened);
}

#[test]
fn empty_generation_and_single_leaf_generation_round_trip() {
    let dir = TempDir::new("shapes");
    let page_path = pages_path(&dir);
    let manifest_path = manifest_path(&dir);

    let mut publisher = RootPublisher::create(&page_path, &manifest_path).expect("create publisher");

    // Empty tree: a single leaf root with no entries and no children.
    let empty = BTreeMap::new();
    let (manifest_empty, _) = publish_generation(&mut publisher, 1, &empty);
    let pinned_empty = publisher
        .snapshot(index_budget())
        .expect("snapshot empty");
    assert_eq!(pinned_empty.root(), manifest_empty);
    read_tree(&pinned_empty, &empty);

    // Single entry: the root is the only page (a leaf with no children).
    let single = entries_for(2, 1);
    let (manifest_single, _) = publish_generation(&mut publisher, 2, &single);
    let pinned_single = publisher
        .snapshot(index_budget())
        .expect("snapshot single");
    assert_eq!(pinned_single.root(), manifest_single);
    read_tree(&pinned_single, &single);

    // The empty root is still readable from its pinned snapshot.
    read_tree(&pinned_empty, &empty);

    drop(pinned_empty);
    drop(pinned_single);
    drop(publisher);

    let reopened = RootPublisher::open(&page_path, &manifest_path).expect("reopen");
    assert_eq!(reopened.root(), Some(manifest_single));
    drop(reopened);
}
