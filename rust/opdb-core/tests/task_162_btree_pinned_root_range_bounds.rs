//! TASK-162: pinned-root range scans must reject inverted bounds, count the
//! pages they read, and keep serving the generation they were pinned at.

use opdb_core::btree_disk::DiskPage;
use opdb_core::btree_manifest::{ManifestError, PinnedRoot, RootPublisher};
use opdb_core::btree_persistent::{Mutation, PersistentBTree};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NONCE: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let nonce = NONCE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "opdb-task-162-{}-{}-{}",
            tag,
            std::process::id(),
            nonce
        ));
        fs::create_dir_all(&path).expect("create temporary directory");
        Self { path }
    }

    fn page_path(&self) -> PathBuf {
        self.path.join("pages.opdb")
    }

    fn manifest_path(&self) -> PathBuf {
        self.path.join("root.manifest")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn key(index: usize) -> Vec<u8> {
    format!("key-{:04}", index).into_bytes()
}

fn value(index: usize) -> Vec<u8> {
    format!("value-{:04}-payload", index).into_bytes()
}

/// Counts the pages reachable from the pinned root using only the public
/// `read_page` path, so the page-count assertions have an independent bound.
fn reachable_pages(pinned: &PinnedRoot) -> usize {
    let mut seen = HashSet::new();
    let mut pending = vec![pinned.root().root_id];
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let page = pinned.read_page(id).expect("reachable page must be readable");
        pending.extend(page.children.iter().copied());
    }
    seen.len()
}

fn oracle_range(
    oracle: &BTreeMap<Vec<u8>, Vec<u8>>, lower: Option<&[u8]>, upper: Option<&[u8]>,
) -> Vec<(Vec<u8>, Vec<u8>)> {
    oracle
        .iter()
        .filter(|(k, _)| lower.is_none_or(|lo| k.as_slice() >= lo))
        .filter(|(k, _)| upper.is_none_or(|hi| k.as_slice() < hi))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// Builds a multi-page tree with `PersistentBTree`, drops it, then opens ONE
/// `RootPublisher` that owns the exclusive lock for the rest of the test. The
/// pinned snapshot is taken from that publisher and newer generations are
/// published through the same publisher, so no second owner is ever opened
/// while a publisher or pinned root is alive.
fn pinned_fixture(
    dir: &TempDir, first_keys: usize, newer_keys: usize,
) -> (RootPublisher, PinnedRoot, BTreeMap<Vec<u8>, Vec<u8>>, u64) {
    // Generation 1: empty root page, built and dropped before any reopen.
    let mut tree = PersistentBTree::create(dir.page_path(), dir.manifest_path())
        .expect("create persistent btree");

    // Generation 2: enough keys to span several leaf pages (a leaf holds at
    // most 8 keys).
    let mut oracle = BTreeMap::new();
    let mut ops = Vec::new();
    for index in 0..first_keys {
        let k = key(index);
        let v = value(index);
        oracle.insert(k.clone(), v.clone());
        ops.push(Mutation::Put(k, v));
    }
    tree.batch(&ops).expect("publish first generation");
    let pinned_generation = tree.generation();
    assert!(pinned_generation >= 2);
    drop(tree);

    // Single owner from here on: the publisher holds the only exclusive lock.
    let mut publisher = RootPublisher::open(dir.page_path(), dir.manifest_path())
        .expect("open publisher after dropping the tree");
    assert_eq!(
        publisher.root().expect("committed root").generation,
        pinned_generation
    );

    let pinned = publisher
        .snapshot(1 << 20)
        .expect("take pinned snapshot");
    assert_eq!(pinned.root().generation, pinned_generation);

    // Publish a newer generation after the snapshot was taken, through the
    // same publisher so the exclusive lock is never re-acquired.
    let next_generation = pinned_generation + 1;
    let mut newer_entries: Vec<(Vec<u8>, Vec<u8>)> = oracle
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    newer_entries[0].1 = b"replaced-in-newer".to_vec();
    for index in first_keys..first_keys + newer_keys {
        newer_entries.push((key(index), value(index)));
    }
    newer_entries.sort_by(|a, b| a.0.cmp(&b.0));

    let mut new_pages = Vec::new();
    let mut child_ids = Vec::new();
    for chunk in newer_entries.chunks(8) {
        let id = publisher.allocate_page_id().expect("allocate leaf id");
        new_pages.push(DiskPage {
            id,
            generation: next_generation,
            entries: chunk.to_vec(),
            children: Vec::new(),
        });
        child_ids.push(id);
    }
    let mut separators = Vec::new();
    for chunk_index in 0..child_ids.len().saturating_sub(1) {
        let last_key = newer_entries[(chunk_index + 1) * 8 - 1].0.clone();
        separators.push((last_key, Vec::new()));
    }
    let root_id = publisher.allocate_page_id().expect("allocate root id");
    new_pages.push(DiskPage {
        id: root_id,
        generation: next_generation,
        entries: separators,
        children: child_ids,
    });
    let published = publisher
        .publish(&new_pages, root_id)
        .expect("publish newer generation");
    assert_eq!(published.generation, next_generation);
    assert!(published.generation > pinned_generation);

    assert_eq!(
        pinned.root().generation, pinned_generation,
        "pinned generation must not change after a later publish"
    );
    (publisher, pinned, oracle, pinned_generation)
}

#[test]
fn pinned_root_range_bounds_and_page_counts() {
    let dir = TempDir::new("bounds");
    let (_publisher, pinned, oracle, pinned_generation) = pinned_fixture(&dir, 40, 8);

    let reachable = reachable_pages(&pinned);
    assert!(reachable > 1, "fixture must span multiple pages, got {reachable}");

    // Full pinned range: every entry of the pinned generation, not the newer one.
    let (full_rows, full_pages) = pinned
        .range_with_page_count(None, None)
        .expect("full pinned range");
    assert_eq!(full_rows, oracle_range(&oracle, None, None));
    assert_eq!(full_rows.len(), oracle.len());
    assert!(full_pages >= 1, "non-empty range must read at least one page");
    assert!(
        full_pages <= reachable,
        "page count {full_pages} exceeds reachable pages {reachable}"
    );

    // Narrow pinned range: lo <= key < hi, ascending order.
    let lo = key(10);
    let hi = key(20);
    let (narrow_rows, narrow_pages) = pinned
        .range_with_page_count(Some(&lo), Some(&hi))
        .expect("narrow pinned range");
    assert_eq!(narrow_rows, oracle_range(&oracle, Some(&lo), Some(&hi)));
    assert!(!narrow_rows.is_empty());
    assert!(narrow_pages >= 1, "non-empty range must read at least one page");
    assert!(narrow_pages <= reachable);
    assert!(
        full_pages >= narrow_pages,
        "full range pages {full_pages} must be at least narrow range pages {narrow_pages}"
    );

    // Range with no matching keys: empty vector, still bounded page count.
    let gap_lo = b"key-0010".to_vec();
    let gap_hi = b"key-0010".to_vec();
    let (empty_rows, empty_pages) = pinned
        .range_with_page_count(Some(&gap_lo), Some(&gap_hi))
        .expect("empty pinned range");
    assert!(empty_rows.is_empty());
    assert!(empty_pages <= reachable);

    // Inverted bounds: empty vector and zero pages, no page read at all.
    let (inverted_rows, inverted_pages) = pinned
        .range_with_page_count(Some(&hi), Some(&lo))
        .expect("inverted bounds");
    assert!(inverted_rows.is_empty());
    assert_eq!(inverted_pages, 0);

    // The pinned snapshot still serves the old generation's value for key 0.
    let (old_rows, _) = pinned
        .range_with_page_count(Some(&key(0)), Some(&key(1)))
        .expect("pinned single key range");
    assert_eq!(old_rows, vec![(key(0), value(0))]);
    assert_eq!(pinned.root().generation, pinned_generation);
}

#[test]
fn pinned_root_range_surfaces_page_read_failures() {
    let dir = TempDir::new("failures");
    let (mut publisher, pinned, _oracle, _generation) = pinned_fixture(&dir, 24, 4);

    // A page id that is not reachable from the pinned root must error.
    let unreachable = pinned
        .read_page(u64::MAX)
        .expect_err("unreachable page id must fail");
    assert!(matches!(unreachable, ManifestError::Pages(_)));

    // A page appended after the snapshot is absent from the frozen index, so
    // the pinned reader rejects it with a page-store error. The fixture has
    // already published one newer generation through this publisher, so the
    // next publish must use the publisher's current committed generation + 1.
    let newer_id = publisher.allocate_page_id().expect("allocate page id");
    let newer_page = DiskPage {
        id: newer_id,
        generation: publisher.root().expect("committed root").generation + 1,
        entries: vec![(b"future".to_vec(), b"future".to_vec())],
        children: Vec::new(),
    };
    let newer_root = publisher
        .publish(&[newer_page], newer_id)
        .expect("publish newer generation");
    assert!(newer_root.generation > pinned.root().generation);

    let newer_read = pinned
        .read_page(newer_id)
        .expect_err("page appended after snapshot must fail");
    assert!(matches!(newer_read, ManifestError::Pages(_)));

    // The pinned scan still returns the pinned generation's rows.
    let (rows, pages) = pinned
        .range_with_page_count(None, None)
        .expect("pinned scan after later publish");
    assert_eq!(rows.len(), 24);
    assert!(pages >= 1);
}
