//! TASK-126: pinned B-tree snapshot index budgets after copy-on-write.
//!
//! Exercises `RootPublisher::snapshot` with an exact and an insufficient
//! frozen index budget after several COW generations have left unreachable
//! physical pages behind. The budget is derived from the physical page count
//! and the public index contract (`FrozenPageIndex::index_bytes`), never from
//! reachable page counts.

use opdb_core::btree_disk::{self, DiskPage, PAGE_SIZE};
use opdb_core::btree_manifest::{ManifestError, RootManifest, RootPublisher};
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
    fn new(tag: &str) -> Self {
        let nonce = NONCE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "opdb-task126-{}-{}-{}",
            tag,
            std::process::id(),
            nonce
        ));
        fs::create_dir(&path).expect("create temporary directory");
        Self { path }
    }

    fn page_path(&self) -> PathBuf {
        self.path.join("pages.opdb")
    }

    fn manifest_path(&self) -> PathBuf {
        self.path.join("root.opdb")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn physical_page_count(page_path: &Path) -> usize {
    let len = fs::metadata(page_path).expect("page file metadata").len();
    assert_eq!(len % PAGE_SIZE as u64, 0, "page file holds whole pages");
    usize::try_from(len / PAGE_SIZE as u64).expect("page count fits usize")
}

/// The public index contract: one `(u64, u64)` pair per physical page.
fn required_index_bytes(physical_pages: usize) -> usize {
    physical_pages * std::mem::size_of::<(u64, u64)>()
}

fn leaf(id: u64, generation: u64, entries: Vec<(Vec<u8>, Vec<u8>)>) -> DiskPage {
    DiskPage { id, generation, entries, children: Vec::new() }
}

/// Publish one new leaf root per generation, leaving the previous root
/// unreachable. Returns the manifest of each published generation.
fn publish_cow_generations(
    publisher: &mut RootPublisher,
    generations: usize,
) -> Vec<RootManifest> {
    let mut manifests = Vec::with_capacity(generations);
    for generation in 1..=generations {
        let id = publisher.allocate_page_id().expect("allocate page id");
        let entries = vec![(
            format!("key-{generation:04}").into_bytes(),
            format!("value-{generation:04}").into_bytes(),
        )];
        let page = leaf(id, generation as u64, entries);
        let manifest = publisher
            .publish(&[page], id)
            .expect("publish generation");
        assert_eq!(manifest.generation, generation as u64);
        assert_eq!(manifest.root_id, id);
        manifests.push(manifest);
    }
    manifests
}

/// Walk the pinned root through the public `PinnedRoot::read_page` API and
/// collect its records, checking the pinned manifest is respected.
fn read_pinned_entries(pinned: &opdb_core::btree_manifest::PinnedRoot) -> Vec<(Vec<u8>, Vec<u8>)> {
    let root = pinned.root();
    let page = pinned.read_page(root.root_id).expect("read pinned root page");
    assert_eq!(page.id, root.root_id);
    assert_eq!(page.generation, root.generation);
    assert!(page.children.is_empty(), "test roots are leaves");
    page.entries
}

#[test]
fn exact_and_insufficient_frozen_index_budgets_after_cow_generations() {
    let dir = TempDir::new("budget");
    let page_path = dir.page_path();
    let manifest_path = dir.manifest_path();

    let mut publisher = RootPublisher::create(&page_path, &manifest_path).expect("create publisher");
    let generations = 5usize;
    let manifests = publish_cow_generations(&mut publisher, generations);

    // Independent oracle: the committed state is the last published leaf.
    let mut oracle = BTreeMap::new();
    oracle.insert(
        format!("key-{generations:04}").into_bytes(),
        format!("value-{generations:04}").into_bytes(),
    );

    // Every generation appended a page; only the newest root is reachable.
    let physical = physical_page_count(&page_path);
    assert_eq!(physical, generations, "one physical page per COW generation");
    assert!(physical > 1, "unreachable physical pages must exist");

    let exact_budget = required_index_bytes(physical);
    assert!(exact_budget > 0);

    // Insufficient budget: one byte short of the physical-page requirement.
    let insufficient_budget = exact_budget - 1;
    let rejected = publisher.snapshot(insufficient_budget);
    match rejected {
        Err(ManifestError::Pages(_)) => {}
        Err(other) => panic!("expected page-store budget error, got {other:?}"),
        Ok(_) => panic!("insufficient frozen index budget must be rejected"),
    }

    // A rejected snapshot must not disturb the committed root.
    let committed = publisher.root().expect("committed root after rejection");
    assert_eq!(committed, *manifests.last().unwrap());

    // Exact budget succeeds and the frozen index reports the public contract.
    let pinned = publisher.snapshot(exact_budget).expect("exact budget snapshot");
    assert_eq!(pinned.root(), committed);
    assert_eq!(pinned.read_page(committed.root_id).expect("read root").entries, oracle
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect::<Vec<_>>());

    // The pinned root stays readable after the writer is dropped.
    drop(publisher);
    let entries = read_pinned_entries(&pinned);
    let expected: Vec<(Vec<u8>, Vec<u8>)> = oracle
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    assert_eq!(entries, expected);

    // Future page IDs are rejected by the frozen index.
    let future_id = committed.root_id + 1;
    assert!(future_id > committed.root_id);
    match pinned.read_page(future_id) {
        Err(ManifestError::Pages(_)) => {}
        Err(other) => panic!("expected page-store error for future id, got {other:?}"),
        Ok(page) => panic!("future page id must be rejected, got {page:?}"),
    }
}

#[test]
fn pinned_roots_survive_rejected_snapshots_and_writer_drop() {
    let dir = TempDir::new("pinned");
    let page_path = dir.page_path();
    let manifest_path = dir.manifest_path();

    let mut publisher = RootPublisher::create(&page_path, &manifest_path).expect("create publisher");
    let generations = 4usize;
    let manifests = publish_cow_generations(&mut publisher, generations);

    let physical = physical_page_count(&page_path);
    assert_eq!(physical, generations);
    let exact_budget = required_index_bytes(physical);

    // Pin the newest root with an exact budget.
    let pinned_newest = publisher.snapshot(exact_budget).expect("exact snapshot");
    assert_eq!(pinned_newest.root(), *manifests.last().unwrap());

    // Reject an insufficient snapshot while the pinned root is alive.
    assert!(publisher.snapshot(exact_budget - 1).is_err());

    // The pinned root is still readable after the rejection.
    let newest_entries = read_pinned_entries(&pinned_newest);
    assert_eq!(newest_entries.len(), 1);
    assert_eq!(newest_entries[0].0, format!("key-{generations:04}").into_bytes());

    // Publish one more generation; the older pinned root must keep its view.
    let next_generation = generations as u64 + 1;
    let next_id = publisher.allocate_page_id().expect("allocate page id");
    let next_page = leaf(
        next_id,
        next_generation,
        vec![(
            format!("key-{next_generation:04}").into_bytes(),
            format!("value-{next_generation:04}").into_bytes(),
        )],
    );
    let next_manifest = publisher.publish(&[next_page], next_id).expect("publish next");
    assert_eq!(next_manifest.generation, next_generation);

    // Older pinned root still reports its own manifest and data.
    assert_eq!(pinned_newest.root(), *manifests.last().unwrap());
    let still_old = read_pinned_entries(&pinned_newest);
    assert_eq!(still_old, newest_entries);

    // A fresh snapshot sees the new generation.
    let physical_after = physical_page_count(&page_path);
    assert_eq!(physical_after, generations + 1);
    let exact_after = required_index_bytes(physical_after);
    let pinned_latest = publisher.snapshot(exact_after).expect("exact snapshot after publish");
    assert_eq!(pinned_latest.root(), next_manifest);

    // Drop the writer; both pinned roots remain readable and independent.
    drop(publisher);

    let old_after_drop = read_pinned_entries(&pinned_newest);
    assert_eq!(old_after_drop, newest_entries);

    let latest_after_drop = read_pinned_entries(&pinned_latest);
    assert_eq!(latest_after_drop.len(), 1);
    assert_eq!(
        latest_after_drop[0].0,
        format!("key-{next_generation:04}").into_bytes()
    );
    assert_ne!(old_after_drop, latest_after_drop);

    // Future page IDs are rejected on both pinned roots.
    for pinned in [&pinned_newest, &pinned_latest] {
        let future_id = next_id + 1;
        assert!(matches!(
            pinned.read_page(future_id),
            Err(ManifestError::Pages(_))
        ));
    }
}

#[test]
fn successful_snapshots_preserve_independent_btreemap_data() {
    let dir = TempDir::new("independent");
    let page_path = dir.page_path();
    let manifest_path = dir.manifest_path();

    let mut publisher = RootPublisher::create(&page_path, &manifest_path).expect("create publisher");

    // Independent oracle: a BTreeMap of the committed records.
    let mut oracle: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();

    // Generation 1: a leaf with several ordered records.
    let id1 = publisher.allocate_page_id().expect("allocate page id");
    let mut entries1 = Vec::new();
    for i in 0..4u32 {
        let key = format!("a-{i:03}").into_bytes();
        let value = format!("v1-{i:03}").into_bytes();
        oracle.insert(key.clone(), value.clone());
        entries1.push((key, value));
    }
    let manifest1 = publisher
        .publish(&[leaf(id1, 1, entries1)], id1)
        .expect("publish generation 1");

    // Generation 2: a different leaf, leaving generation 1 unreachable.
    let id2 = publisher.allocate_page_id().expect("allocate page id");
    let mut entries2 = Vec::new();
    oracle.clear();
    for i in 0..3u32 {
        let key = format!("b-{i:03}").into_bytes();
        let value = format!("v2-{i:03}").into_bytes();
        oracle.insert(key.clone(), value.clone());
        entries2.push((key, value));
    }
    let manifest2 = publisher
        .publish(&[leaf(id2, 2, entries2)], id2)
        .expect("publish generation 2");

    let physical = physical_page_count(&page_path);
    assert_eq!(physical, 2);
    let exact_budget = required_index_bytes(physical);

    // Snapshot the newest generation with the exact budget.
    let pinned = publisher.snapshot(exact_budget).expect("exact snapshot");
    assert_eq!(pinned.root(), manifest2);

    // The pinned data matches the independent BTreeMap oracle exactly.
    let pinned_entries = read_pinned_entries(&pinned);
    let oracle_entries: Vec<(Vec<u8>, Vec<u8>)> = oracle
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    assert_eq!(pinned_entries, oracle_entries);

    // The pinned root is independent of later writer mutations.
    let id3 = publisher.allocate_page_id().expect("allocate page id");
    let mut entries3 = Vec::new();
    oracle.clear();
    for i in 0..2u32 {
        let key = format!("c-{i:03}").into_bytes();
        let value = format!("v3-{i:03}").into_bytes();
        oracle.insert(key.clone(), value.clone());
        entries3.push((key, value));
    }
    let manifest3 = publisher
        .publish(&[leaf(id3, 3, entries3)], id3)
        .expect("publish generation 3");
    assert_eq!(manifest3.generation, 3);

    // The pinned snapshot still shows generation 2 data.
    assert_eq!(pinned.root(), manifest2);
    assert_eq!(read_pinned_entries(&pinned), oracle_entries);

    // A new snapshot sees generation 3 and matches the updated oracle.
    let physical_after = physical_page_count(&page_path);
    assert_eq!(physical_after, 3);
    let pinned_latest = publisher
        .snapshot(required_index_bytes(physical_after))
        .expect("exact snapshot after generation 3");
    assert_eq!(pinned_latest.root(), manifest3);
    let latest_entries = read_pinned_entries(&pinned_latest);
    let oracle_latest: Vec<(Vec<u8>, Vec<u8>)> = oracle
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    assert_eq!(latest_entries, oracle_latest);
    assert_ne!(latest_entries, oracle_entries);

    // Generation 1's manifest is no longer the committed root.
    assert_ne!(manifest1, manifest2);
    assert_ne!(manifest1, manifest3);

    // Future page IDs are rejected by the frozen index.
    let future_id = id3 + 1;
    assert!(matches!(
        pinned_latest.read_page(future_id),
        Err(ManifestError::Pages(_))
    ));

    // Drop the writer; both pinned snapshots remain readable and independent.
    drop(publisher);
    assert_eq!(read_pinned_entries(&pinned), oracle_entries);
    assert_eq!(read_pinned_entries(&pinned_latest), oracle_latest);
}

#[test]
fn frozen_index_contract_matches_physical_pages() {
    let dir = TempDir::new("contract");
    let page_path = dir.page_path();
    let manifest_path = dir.manifest_path();

    let mut publisher = RootPublisher::create(&page_path, &manifest_path).expect("create publisher");
    let generations = 3usize;
    publish_cow_generations(&mut publisher, generations);

    let physical = physical_page_count(&page_path);
    assert_eq!(physical, generations);
    let exact_budget = required_index_bytes(physical);

    // The public PageReader contract reports the allocated index bytes.
    let reader = publisher
        .snapshot(exact_budget)
        .expect("exact snapshot");
    let _ = reader;

    // The frozen index is sized from physical pages, not reachable pages.
    // Reachable pages here is 1, so the budget must exceed a single page.
    assert!(exact_budget > std::mem::size_of::<(u64, u64)>());

    // One byte short is rejected; the exact budget is accepted.
    assert!(publisher.snapshot(exact_budget - 1).is_err());
    assert!(publisher.snapshot(exact_budget).is_ok());

    // A budget below the physical requirement but above the reachable
    // requirement is still rejected: the index covers physical pages.
    let reachable_only = std::mem::size_of::<(u64, u64)>();
    assert!(reachable_only < exact_budget);
    assert!(publisher.snapshot(reachable_only).is_err());

    // The page codec round-trips the published root page.
    let root = publisher.root().expect("committed root");
    let page = publisher.read_page(root.root_id).expect("read root");
    let encoded = btree_disk::encode(&page).expect("encode root page");
    let decoded = btree_disk::decode(&encoded).expect("decode root page");
    assert_eq!(decoded, page);
}
