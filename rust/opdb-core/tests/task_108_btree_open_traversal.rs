//! TASK-108: opening a committed tree must not perform a second full row
//! traversal after the validated reachability traversal. Row counts and
//! entries are compared against an independent `BTreeMap` oracle.

use opdb_core::btree_disk::{self, DiskPage, PageStore};
use opdb_core::btree_manifest::{ManifestError, RootManifest, RootPublisher};
use opdb_core::btree_persistent::{Mutation, PersistentBTree};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NONCE: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nonce = NONCE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "opdb-task108-{}-{}-{}", tag, std::process::id(), nonce
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }

    fn pages(&self) -> PathBuf { self.0.join("pages.opdb") }
    fn manifest(&self) -> PathBuf { self.0.join("root.opdbm") }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn key(i: usize) -> Vec<u8> { format!("key-{:05}", i).into_bytes() }

fn value(i: usize) -> Vec<u8> {
    // Vary sizes so pages split across multiple levels.
    let pad = (i % 7) * 24;
    let mut v = format!("value-{:05}-", i).into_bytes();
    v.extend(std::iter::repeat(b'x').take(pad));
    v
}

fn oracle_entries(map: &BTreeMap<Vec<u8>, Vec<u8>>) -> Vec<(Vec<u8>, Vec<u8>)> {
    map.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
}

fn assert_matches_oracle(tree: &mut PersistentBTree, map: &BTreeMap<Vec<u8>, Vec<u8>>) {
    let entries = tree.entries().expect("entries");
    assert_eq!(entries, oracle_entries(map));
    for (k, v) in map {
        assert_eq!(tree.get(k).expect("get"), Some(v.clone()));
    }
    assert_eq!(tree.get(b"absent-key").expect("get absent"), None);
}

fn apply(tree: &mut PersistentBTree, map: &mut BTreeMap<Vec<u8>, Vec<u8>>, ops: &[Mutation]) {
    let count = tree.batch(ops).expect("batch");
    for op in ops {
        match op {
            Mutation::Put(k, v) => { map.insert(k.clone(), v.clone()); }
            Mutation::Delete(k) => { map.remove(k); }
        }
    }
    assert_eq!(count, map.len(), "batch returns committed row count");
}

fn put(i: usize) -> Mutation { Mutation::Put(key(i), value(i)) }

#[test]
fn empty_tree_reopens_with_zero_rows() {
    let dir = TempDir::new("empty");
    let map = BTreeMap::new();
    {
        let mut tree = PersistentBTree::create(dir.pages(), dir.manifest()).expect("create");
        assert_matches_oracle(&mut tree, &map);
        assert_eq!(tree.batch(&[]).expect("empty batch"), 0);
    }
    let mut tree = PersistentBTree::open(dir.pages(), dir.manifest()).expect("reopen empty");
    assert_matches_oracle(&mut tree, &map);
    // The committed length must be known without a second traversal: an
    // empty batch reports it directly.
    assert_eq!(tree.batch(&[]).expect("empty batch after reopen"), 0);
    assert_eq!(tree.entries().expect("entries").len(), 0);
}

#[test]
fn multi_level_tree_reopens_with_oracle_row_count() {
    let dir = TempDir::new("multilevel");
    let mut map = BTreeMap::new();
    {
        let mut tree = PersistentBTree::create(dir.pages(), dir.manifest()).expect("create");
        let ops: Vec<Mutation> = (0..400).map(put).collect();
        apply(&mut tree, &mut map, &ops);
        assert_matches_oracle(&mut tree, &map);
    }
    let mut tree = PersistentBTree::open(dir.pages(), dir.manifest()).expect("reopen");
    assert_matches_oracle(&mut tree, &map);
    assert_eq!(tree.batch(&[]).expect("empty batch after reopen"), map.len());
    // A no-op delete of an absent key must not change the committed length.
    assert_eq!(tree.delete(b"missing").expect("delete absent"), None);
    assert_eq!(tree.batch(&[]).expect("empty batch"), map.len());
}

#[test]
fn reopened_cow_tree_with_unreachable_old_pages_matches_oracle() {
    let dir = TempDir::new("cow");
    let mut map = BTreeMap::new();
    {
        let mut tree = PersistentBTree::create(dir.pages(), dir.manifest()).expect("create");
        let ops: Vec<Mutation> = (0..300).map(put).collect();
        apply(&mut tree, &mut map, &ops);
        // Replacements take the COW path and leave older pages unreachable.
        for i in (0..300).step_by(3) {
            let new_value = format!("replaced-{:05}", i).into_bytes();
            apply(&mut tree, &mut map, &[Mutation::Put(key(i), new_value)]);
        }
        // Deletes and inserts rebuild the tree, orphaning more pages.
        let deletes: Vec<Mutation> = (0..300).step_by(11)
            .map(|i| Mutation::Delete(key(i))).collect();
        apply(&mut tree, &mut map, &deletes);
        let inserts: Vec<Mutation> = (300..360).map(put).collect();
        apply(&mut tree, &mut map, &inserts);
        assert_matches_oracle(&mut tree, &map);
    }
    let mut tree = PersistentBTree::open(dir.pages(), dir.manifest()).expect("reopen cow");
    assert_matches_oracle(&mut tree, &map);
    assert_eq!(tree.batch(&[]).expect("empty batch after reopen"), map.len());
    // Further mutation after reopen keeps the oracle in sync.
    apply(&mut tree, &mut map, &[put(999), Mutation::Delete(key(1))]);
    assert_matches_oracle(&mut tree, &map);
}

fn reachable_ids(pages: &mut PageStore, root_id: u64) -> Vec<u64> {
    let mut out = Vec::new();
    let mut pending = vec![root_id];
    while let Some(id) = pending.pop() {
        out.push(id);
        let page = pages.read_page(id).expect("read reachable page");
        pending.extend(page.children);
    }
    out
}

/// Overwrite one reachable page in place with a mutated, still-encodable
/// version of itself. The caller chooses the page and the mutation.
fn corrupt_reachable_page(
    dir: &TempDir,
    choose: impl FnOnce(&mut PageStore, &RootManifest) -> u64,
    mutate: impl FnOnce(&mut DiskPage),
) {
    let manifest_bytes = fs::read(dir.manifest()).expect("read manifest");
    let manifest = opdb_core::btree_manifest::decode_manifest(&manifest_bytes)
        .expect("decode manifest");
    let mut store = PageStore::open(dir.pages()).expect("open store");
    let target = choose(&mut store, &manifest);
    let mut page = store.read_page(target).expect("read target page");
    mutate(&mut page);
    let encoded = btree_disk::encode(&page).expect("encode corrupted page");
    drop(store);
    // Overwrite the target page bytes in place, keeping the file length.
    let mut bytes = fs::read(dir.pages()).expect("read pages file");
    let offset = ((target - 1) as usize) * btree_disk::PAGE_SIZE;
    bytes[offset..offset + encoded.len()].copy_from_slice(&encoded);
    fs::write(dir.pages(), bytes).expect("write corrupted pages file");
}

/// Find a reachable leaf that is not the leftmost child of its parent, so it
/// has a real lower separator bound, and return that bound.
fn non_leftmost_leaf_lower_bound(pages: &mut PageStore, root_id: u64) -> (u64, Vec<u8>) {
    let mut pending = vec![root_id];
    while let Some(id) = pending.pop() {
        let page = pages.read_page(id).expect("read reachable page");
        if page.children.is_empty() {
            continue;
        }
        for (i, &child) in page.children.iter().enumerate() {
            if i > 0 {
                let child_page = pages.read_page(child).expect("read child page");
                if child_page.children.is_empty() {
                    return (child, page.entries[i - 1].0.clone());
                }
            }
            pending.push(child);
        }
    }
    panic!("expected a non-leftmost reachable leaf with a lower separator bound");
}

#[test]
fn corrupt_reachable_page_is_rejected_on_open() {
    let dir = TempDir::new("corrupt");
    {
        let mut tree = PersistentBTree::create(dir.pages(), dir.manifest()).expect("create");
        let ops: Vec<Mutation> = (0..200).map(put).collect();
        tree.batch(&ops).expect("batch");
    }
    // A reachable page whose generation is newer than the published root is
    // a corruption the validated traversal must still reject.
    corrupt_reachable_page(
        &dir,
        |store, manifest| {
            let ids = reachable_ids(store, manifest.root_id);
            *ids.last().expect("at least one reachable page")
        },
        |page| {
            page.generation = u64::MAX;
        },
    );
    match PersistentBTree::open(dir.pages(), dir.manifest()) {
        Err(opdb_core::btree_persistent::PersistentError::Storage(
            ManifestError::InvalidGraph { .. }
        )) => {}
        other => panic!("expected InvalidGraph, got {:?}", other.map(|_| "ok")),
    }
}

#[test]
fn corrupt_reachable_page_outside_separators_is_rejected_on_open() {
    let dir = TempDir::new("corrupt-range");
    {
        let mut tree = PersistentBTree::create(dir.pages(), dir.manifest()).expect("create");
        let ops: Vec<Mutation> = (0..200).map(put).collect();
        tree.batch(&ops).expect("batch");
    }
    // Replace a reachable leaf's records with a single structurally valid
    // record whose key sorts below that leaf's own lower parent separator.
    // The leaf is chosen as a non-leftmost child so a lower bound exists; the
    // page still encodes within 4096 bytes, so only the graph-level separator
    // check can reject it.
    let (leaf_id, lower_bound) = {
        let manifest_bytes = fs::read(dir.manifest()).expect("read manifest");
        let manifest = opdb_core::btree_manifest::decode_manifest(&manifest_bytes)
            .expect("decode manifest");
        let mut store = PageStore::open(dir.pages()).expect("open store");
        non_leftmost_leaf_lower_bound(&mut store, manifest.root_id)
    };
    let bad_key = {
        // Choose a structurally valid key strictly below the lower separator.
        // Appending to the separator would sort greater, so instead we
        // decrement the last byte (or use a single 0x00 byte if the
        // separator is a single zero byte).
        let k = if lower_bound.is_empty() {
            vec![0x00]
        } else {
            let mut k = lower_bound.clone();
            let last = k.len() - 1;
            if k[last] > 0 {
                k[last] -= 1;
            } else {
                k = vec![0x00];
            }
            k
        };
        assert!(k.as_slice() < lower_bound.as_slice(),
            "bad_key {:?} must sort below lower_bound {:?}", k, lower_bound);
        k
    };
    corrupt_reachable_page(
        &dir,
        |_store, _manifest| leaf_id,
        |page| {
            page.entries = vec![(bad_key.clone(), b"v".to_vec())];
        },
    );
    match PersistentBTree::open(dir.pages(), dir.manifest()) {
        Err(opdb_core::btree_persistent::PersistentError::Storage(
            ManifestError::InvalidGraph { .. }
        )) => {}
        other => panic!("expected InvalidGraph, got {:?}", other.map(|_| "ok")),
    }
}

#[test]
fn verify_reachable_page_count_semantics_are_preserved() {
    let dir = TempDir::new("pagecount");
    {
        let mut tree = PersistentBTree::create(dir.pages(), dir.manifest()).expect("create");
        let ops: Vec<Mutation> = (0..250).map(put).collect();
        tree.batch(&ops).expect("batch");
    }
    let manifest_bytes = fs::read(dir.manifest()).expect("read manifest");
    let manifest: RootManifest = opdb_core::btree_manifest::decode_manifest(&manifest_bytes)
        .expect("decode manifest");
    let mut store = PageStore::open(dir.pages()).expect("open store");
    let page_count = opdb_core::btree_recovery::verify_reachable(&mut store, manifest)
        .expect("verify_reachable");
    let (page_count_with_rows, rows) =
        opdb_core::btree_recovery::verify_reachable_with_rows(&mut store, manifest)
            .expect("verify_reachable_with_rows");
    assert_eq!(page_count, page_count_with_rows);
    assert_eq!(rows, 250);
    assert!(page_count > 1, "expected a multi-page tree, got {}", page_count);
}

#[test]
fn open_page_reads_are_observable_and_bounded() {
    let dir = TempDir::new("reads");
    {
        let mut tree = PersistentBTree::create(dir.pages(), dir.manifest()).expect("create");
        let ops: Vec<Mutation> = (0..250).map(put).collect();
        tree.batch(&ops).expect("batch");
    }
    let manifest_bytes = fs::read(dir.manifest()).expect("read manifest");
    let manifest = opdb_core::btree_manifest::decode_manifest(&manifest_bytes)
        .expect("decode manifest");
    let mut store = PageStore::open(dir.pages()).expect("open store");
    let reachable = reachable_ids(&mut store, manifest.root_id).len();
    drop(store);

    // Count page reads during open through the publisher's cache statistics.
    let mut publisher = RootPublisher::open(dir.pages(), dir.manifest()).expect("open publisher");
    let stats = publisher.page_cache_stats();
    let _ = publisher.root();
    // The validated traversal reads each reachable page once; the root is
    // additionally read once by open before traversal. No second traversal.
    assert!(
        stats.misses <= reachable as u64 + 1,
        "open read {} pages, reachable {} (second traversal suspected)",
        stats.misses, reachable
    );
}
