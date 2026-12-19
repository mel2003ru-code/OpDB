//! TASK-117: verify bounded binary-key ranges across pinned B-tree roots.
//!
//! Each published generation is traversed through the public `PinnedRoot`
//! `read_page` graph in order and compared against an independent `BTreeMap`
//! oracle. Internal separator entries and empty ranges are included, old
//! snapshots are re-checked after later publications and after the writer is
//! dropped, and reopen is verified after the last snapshot is dropped.
//!
//! Note: `RootPublisher::snapshot(index_budget_bytes)` sizes the frozen page
//! index, not the page cache. The index budget must cover the pages present
//! when the snapshot is taken (16 bytes per page ID).
//!
//! Note: `RootPublisher::open` acquires the manifest owner lock first, so a
//! still-held publisher or pinned clone surfaces as `ManifestError::Busy`.

#![cfg(unix)]

use opdb_core::btree_disk::DiskPage;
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
            "opdb-task117-{}-{}-{}",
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

/// Bounded index budget covering the frozen page index for the small page
/// files used here (16 bytes per page ID; 64 KiB covers 4096 pages).
fn index_budget() -> usize {
    64 * 1024
}

fn key(index: usize) -> Vec<u8> {
    // Fixed-width big-endian keys keep byte order equal to numeric order.
    (index as u32).to_be_bytes().to_vec()
}

fn value(generation: u64, index: usize) -> Vec<u8> {
    format!("gen{generation}-row{index}").into_bytes()
}

/// One published generation: the root page plus every page it reaches.
struct Generation {
    root_id: u64,
    pages: Vec<DiskPage>,
    oracle: BTreeMap<Vec<u8>, Vec<u8>>,
}

/// Build a balanced two-level tree: one root page whose children are leaf
/// pages. Every non-root leaf holds at least one entry so the recovery
/// verifier does not reject it as an empty non-root leaf. For trees with more
/// than one entry the root holds promoted separator entries (real records)
/// and there are exactly `separators + 1` nonempty children. For empty or
/// single-entry trees the root is the only page (a leaf with no children).
fn build_generation(
    publisher: &mut RootPublisher,
    generation: u64,
    entries: &BTreeMap<Vec<u8>, Vec<u8>>,
) -> Generation {
    let mut pages = Vec::new();
    let all: Vec<(&Vec<u8>, &Vec<u8>)> = entries.iter().collect();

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

    // Split the sorted records into three nonempty leaves and promote the
    // first record of the second and third leaves into the root as internal
    // separator entries. Promoted keys do not appear in the children.
    let third = all.len() / 3;
    let second = (2 * all.len()) / 3;
    let (left_slice, rest) = all.split_at(third);
    let (middle_slice, right_slice) = rest.split_at(second - third);

    let (sep1, middle_leaf_slice) = middle_slice
        .split_first()
        .expect("middle slice must be nonempty for multi-entry tree");
    let (sep2, right_leaf_slice) = right_slice
        .split_first()
        .expect("right slice must be nonempty for multi-entry tree");

    let mut child_ids = Vec::new();
    for slice in [left_slice, middle_leaf_slice, right_leaf_slice] {
        assert!(!slice.is_empty(), "non-root leaf must not be empty");
        let id = publisher.allocate_page_id().expect("allocate leaf id");
        let leaf_entries: Vec<(Vec<u8>, Vec<u8>)> = slice
            .iter()
            .map(|(k, v)| ((*k).clone(), (*v).clone()))
            .collect();
        pages.push(DiskPage {
            id,
            generation,
            entries: leaf_entries,
            children: Vec::new(),
        });
        child_ids.push(id);
    }

    let root_id = publisher.allocate_page_id().expect("allocate root id");
    let separators = vec![
        (sep1.0.clone(), sep1.1.clone()),
        (sep2.0.clone(), sep2.1.clone()),
    ];
    pages.push(DiskPage {
        id: root_id,
        generation,
        entries: separators,
        children: child_ids,
    });

    Generation {
        root_id,
        pages,
        oracle: entries.clone(),
    }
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

/// In-order traversal of the public pinned read_page graph. Internal separator
/// entries are emitted between their neighbouring child subtrees, exactly as
/// the on-disk B-tree stores them.
fn walk_pinned(
    root: &PinnedRoot,
    id: u64,
    out: &mut Vec<(Vec<u8>, Vec<u8>)>,
    visited: &mut usize,
) -> Result<(), ManifestError> {
    let page: DiskPage = root.read_page(id)?;
    *visited += 1;
    if page.children.is_empty() {
        out.extend(page.entries);
        return Ok(());
    }
    assert_eq!(
        page.children.len(),
        page.entries.len() + 1,
        "branch page must have one more child than separator"
    );
    for (index, entry) in page.entries.into_iter().enumerate() {
        walk_pinned(root, page.children[index], out, visited)?;
        out.push(entry);
    }
    walk_pinned(
        root,
        *page.children.last().expect("branch has children"),
        out,
        visited,
    )?;
    Ok(())
}

fn pinned_entries(root: &PinnedRoot) -> (Vec<(Vec<u8>, Vec<u8>)>, usize) {
    let manifest = root.root();
    let mut out = Vec::new();
    let mut visited = 0usize;
    walk_pinned(root, manifest.root_id, &mut out, &mut visited)
        .expect("pinned graph traversal must succeed");
    (out, visited)
}

/// Independent oracle: full entries and inclusive bounded ranges from a
/// separate `BTreeMap` per generation.
fn oracle_range(
    oracle: &BTreeMap<Vec<u8>, Vec<u8>>,
    lower: Option<&[u8]>,
    upper: Option<&[u8]>,
) -> Vec<(Vec<u8>, Vec<u8>)> {
    if matches!((lower, upper), (Some(lo), Some(hi)) if lo > hi) {
        return Vec::new();
    }
    oracle
        .iter()
        .filter(|(k, _)| {
            lower.is_none_or(|lo| k.as_slice() >= lo)
                && upper.is_none_or(|hi| k.as_slice() <= hi)
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// Bounded binary-key range queries, including empty ranges and bounds that
/// fall between stored keys.
fn range_queries() -> Vec<(Option<Vec<u8>>, Option<Vec<u8>>)> {
    let mut queries: Vec<(Option<Vec<u8>>, Option<Vec<u8>>)> = vec![
        (None, None),
        (Some(key(0)), Some(key(0))),
        (Some(key(0)), Some(key(1))),
        (Some(key(3)), Some(key(7))),
        (Some(key(5)), Some(key(5))),
        (Some(key(9)), Some(key(9))),
        (Some(key(10)), Some(key(20))),
        (Some(key(17)), Some(key(17))),
        (Some(key(24)), Some(key(40))),
        (Some(key(31)), Some(key(31))),
        (Some(key(40)), Some(key(40))),
        (Some(key(41)), Some(key(60))),
        (Some(key(0)), Some(key(1000))),
        (Some(key(1000)), Some(key(2000))),
        (Some(key(2000)), Some(key(1000))),
        (Some(key(7)), Some(key(6))),
        (Some(key(12)), None),
        (None, Some(key(12))),
        (Some(key(0)), None),
        (None, Some(key(0))),
    ];
    // Bounds that do not equal any stored key: key(5) with a trailing byte
    // sorts strictly between key(5) and key(6).
    let mut between_low = key(5);
    between_low.push(0x80);
    let mut between_high = key(6);
    between_high.push(0x01);
    queries.push((Some(between_low.clone()), Some(between_high.clone())));
    queries.push((Some(between_low.clone()), Some(between_low.clone())));
    queries.push((Some(between_high.clone()), Some(between_high.clone())));
    queries.push((Some(between_low), None));
    queries.push((None, Some(between_high)));
    queries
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
            assert!(!leaf.entries.is_empty(), "non-root leaf must not be empty");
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

fn check_snapshot(
    label: &str,
    root: &PinnedRoot,
    oracle: &BTreeMap<Vec<u8>, Vec<u8>>,
    expected_generation: u64,
) {
    let manifest = root.root();
    assert_eq!(manifest.generation, expected_generation, "{label}: generation");
    read_tree(root, oracle);

    let (entries, visited) = pinned_entries(root);
    assert!(visited >= 1, "{label}: traversal must read at least the root");
    let expected: Vec<(Vec<u8>, Vec<u8>)> = oracle
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    assert_eq!(entries, expected, "{label}: in-order traversal must match oracle");

    for (lower, upper) in range_queries() {
        let observed: Vec<(Vec<u8>, Vec<u8>)> = entries
            .iter()
            .filter(|(k, _)| {
                lower.as_deref().is_none_or(|lo| k.as_slice() >= lo)
                    && upper.as_deref().is_none_or(|hi| k.as_slice() <= hi)
            })
            .cloned()
            .collect();
        let expected = oracle_range(oracle, lower.as_deref(), upper.as_deref());
        assert_eq!(
            observed, expected,
            "{label}: range {lower:?}..={upper:?} must match oracle"
        );
    }
}

/// A page ID that is not part of the pinned generation must be rejected.
fn assert_future_page_rejected(root: &PinnedRoot, future_id: u64) {
    match root.read_page(future_id) {
        Err(ManifestError::Pages(_)) => {}
        Err(other) => panic!("expected page-store rejection for future page, got {other:?}"),
        Ok(page) => panic!("future page {future_id} must not be readable: {page:?}"),
    }
}

#[test]
fn pinned_roots_serve_bounded_ranges_across_generations() {
    let dir = TempDir::new("ranges");
    let page_path = pages_path(&dir);
    let manifest_path = manifest_path(&dir);

    let mut publisher = RootPublisher::create(&page_path, &manifest_path).expect("create publisher");
    assert!(publisher.root().is_none());

    // Generation 1: empty tree (root leaf with no entries).
    let oracle1: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let (manifest1, ids1) = publish_generation(&mut publisher, 1, &oracle1);
    assert_eq!(publisher.root(), Some(manifest1));
    let pinned1 = publisher.snapshot(index_budget()).expect("snapshot generation 1");
    assert_eq!(pinned1.root(), manifest1);

    // Generation 2: single-entry tree (root leaf).
    let mut oracle2 = BTreeMap::new();
    oracle2.insert(key(5), value(2, 5));
    let (manifest2, ids2) = publish_generation(&mut publisher, 2, &oracle2);
    assert_eq!(publisher.root(), Some(manifest2));
    let pinned2 = publisher.snapshot(index_budget()).expect("snapshot generation 2");
    assert_eq!(pinned2.root(), manifest2);

    // Generation 3: multi-level tree with internal separator entries.
    let mut oracle3 = BTreeMap::new();
    for i in 0..40 {
        oracle3.insert(key(i), value(3, i));
    }
    let (manifest3, ids3) = publish_generation(&mut publisher, 3, &oracle3);
    assert_eq!(publisher.root(), Some(manifest3));
    let pinned3 = publisher.snapshot(index_budget()).expect("snapshot generation 3");
    assert_eq!(pinned3.root(), manifest3);

    // Generation 4: a different key set, published while 1..=3 stay pinned.
    let mut oracle4 = BTreeMap::new();
    for i in (0..60).step_by(2) {
        oracle4.insert(key(i), value(4, i));
    }
    let (manifest4, ids4) = publish_generation(&mut publisher, 4, &oracle4);
    assert_eq!(publisher.root(), Some(manifest4));
    let pinned4 = publisher.snapshot(index_budget()).expect("snapshot generation 4");
    assert_eq!(pinned4.root(), manifest4);

    // Every pinned root is checked against its own oracle while the writer is
    // still alive and after later publications have appended more pages.
    check_snapshot("gen1", &pinned1, &oracle1, 1);
    check_snapshot("gen2", &pinned2, &oracle2, 2);
    check_snapshot("gen3", &pinned3, &oracle3, 3);
    check_snapshot("gen4", &pinned4, &oracle4, 4);

    // Pages published after a snapshot must not be reachable through it.
    let future_id = *ids4.last().expect("generation 4 has pages");
    assert_future_page_rejected(&pinned1, future_id);
    assert_future_page_rejected(&pinned2, future_id);
    assert_future_page_rejected(&pinned3, future_id);
    assert!(ids1.iter().all(|id| !ids4.contains(id)));
    assert!(ids2.iter().all(|id| !ids4.contains(id)));
    assert!(ids3.iter().all(|id| !ids4.contains(id)));

    // Reopen must be refused while the writer still owns the locks.
    assert!(matches!(
        RootPublisher::open(&page_path, &manifest_path),
        Err(ManifestError::Busy)
    ));

    // Drop the writer; pinned snapshots keep the page file readable.
    drop(publisher);

    check_snapshot("gen1-after-writer-drop", &pinned1, &oracle1, 1);
    check_snapshot("gen2-after-writer-drop", &pinned2, &oracle2, 2);
    check_snapshot("gen3-after-writer-drop", &pinned3, &oracle3, 3);
    check_snapshot("gen4-after-writer-drop", &pinned4, &oracle4, 4);

    // Reopen is still refused while any pinned snapshot is alive.
    assert!(matches!(
        RootPublisher::open(&page_path, &manifest_path),
        Err(ManifestError::Busy)
    ));

    // Keep the oracles alive for the post-reopen checks, then drop snapshots.
    let snapshots = vec![
        (pinned1, oracle1, 1u64),
        (pinned2, oracle2, 2u64),
        (pinned3, oracle3, 3u64),
        (pinned4, oracle4.clone(), 4u64),
    ];
    drop(snapshots);

    // After the last snapshot drops, reopen must succeed and expose the last
    // published generation with the same full entries and ranges.
    let mut reopened = RootPublisher::open(&page_path, &manifest_path).expect("reopen after snapshots drop");
    assert_eq!(reopened.root(), Some(manifest4));
    let reopened_snapshot = reopened.snapshot(index_budget()).expect("snapshot reopened publisher");
    assert_eq!(reopened_snapshot.root(), manifest4);
    check_snapshot("reopened-gen4", &reopened_snapshot, &oracle4, 4);

    // The reopened publisher still rejects pages from no generation at all.
    let unknown_id = ids4.iter().copied().max().expect("generation 4 has pages") + 1_000;
    assert_future_page_rejected(&reopened_snapshot, unknown_id);

    drop(reopened_snapshot);
    drop(reopened);
}
