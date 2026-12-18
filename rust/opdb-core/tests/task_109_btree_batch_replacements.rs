//! TASK-109: shared-node copy-on-write paths for batches of replacements.
//!
//! An independent `BTreeMap` oracle checks last-write-wins semantics, reopen
//! durability, and that a replacement batch appends far fewer pages than a
//! full rebuild of the same tree.

use opdb_core::btree_persistent::{Mutation, PersistentBTree};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NONCE: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let nonce = NONCE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "opdb-task109-{}-{}-{}",
            std::process::id(),
            label,
            nonce
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn pages(&self) -> PathBuf {
        self.path.join("pages.bin")
    }

    fn manifest(&self) -> PathBuf {
        self.path.join("root.manifest")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn key(index: usize) -> Vec<u8> {
    format!("key-{:05}", index).into_bytes()
}

fn value(tag: &str, index: usize) -> Vec<u8> {
    format!("{}-{:05}", tag, index).into_bytes()
}

fn page_file_len(dir: &TempDir) -> u64 {
    fs::metadata(dir.pages()).expect("page file metadata").len()
}

fn assert_matches_oracle(tree: &mut PersistentBTree, oracle: &BTreeMap<Vec<u8>, Vec<u8>>) {
    let actual = tree.entries().expect("entries");
    let expected: Vec<(Vec<u8>, Vec<u8>)> = oracle
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    assert_eq!(actual, expected);
}

fn seed_tree(dir: &TempDir, count: usize) -> (PersistentBTree, BTreeMap<Vec<u8>, Vec<u8>>) {
    let mut tree = PersistentBTree::create(dir.pages(), dir.manifest()).expect("create tree");
    let mut oracle = BTreeMap::new();
    let ops: Vec<Mutation> = (0..count)
        .map(|i| {
            let k = key(i);
            let v = value("seed", i);
            oracle.insert(k.clone(), v.clone());
            Mutation::Put(k, v)
        })
        .collect();
    let count_after = tree.batch(&ops).expect("seed batch");
    assert_eq!(count_after, count);
    assert_matches_oracle(&mut tree, &oracle);
    (tree, oracle)
}

/// Replacements of keys that live in the same leaf page.
#[test]
fn adjacent_leaf_replacements_match_oracle_after_reopen() {
    let dir = TempDir::new("adjacent");
    let (mut tree, mut oracle) = seed_tree(&dir, 64);

    let targets = [3usize, 4, 5, 6];
    let ops: Vec<Mutation> = targets
        .iter()
        .map(|&i| {
            let k = key(i);
            let v = value("adjacent", i);
            oracle.insert(k.clone(), v.clone());
            Mutation::Put(k, v)
        })
        .collect();

    let before = page_file_len(&dir);
    let generation_before = tree.generation();
    let count = tree.batch(&ops).expect("replacement batch");
    let after = page_file_len(&dir);

    assert_eq!(count, oracle.len());
    assert_eq!(tree.generation(), generation_before + 1);
    assert_matches_oracle(&mut tree, &oracle);
    // A shared-ancestor batch must not rewrite the whole tree.
    assert!(after > before, "replacement batch must append pages");
    assert!(
        after - before < before,
        "replacement batch appended {} bytes over a {}-byte tree",
        after - before,
        before
    );

    drop(tree);
    let mut reopened = PersistentBTree::open(dir.pages(), dir.manifest()).expect("reopen");
    assert_matches_oracle(&mut reopened, &oracle);
    assert_eq!(reopened.generation(), generation_before + 1);
}

/// Replacements of keys in distant leaves that share only the root.
#[test]
fn distant_leaf_replacements_match_oracle_after_reopen() {
    let dir = TempDir::new("distant");
    let (mut tree, mut oracle) = seed_tree(&dir, 200);

    let targets = [0usize, 50, 100, 150, 199];
    let ops: Vec<Mutation> = targets
        .iter()
        .map(|&i| {
            let k = key(i);
            let v = value("distant", i);
            oracle.insert(k.clone(), v.clone());
            Mutation::Put(k, v)
        })
        .collect();

    let before = page_file_len(&dir);
    let generation_before = tree.generation();
    let count = tree.batch(&ops).expect("replacement batch");
    let after = page_file_len(&dir);

    assert_eq!(count, oracle.len());
    assert_eq!(tree.generation(), generation_before + 1);
    assert_matches_oracle(&mut tree, &oracle);
    assert!(after > before, "replacement batch must append pages");
    assert!(
        after - before < before,
        "replacement batch appended {} bytes over a {}-byte tree",
        after - before,
        before
    );

    drop(tree);
    let mut reopened = PersistentBTree::open(dir.pages(), dir.manifest()).expect("reopen");
    assert_matches_oracle(&mut reopened, &oracle);
}

/// Repeated keys in one batch must follow last-write-wins.
#[test]
fn repeated_keys_use_last_write_wins() {
    let dir = TempDir::new("repeated");
    let (mut tree, mut oracle) = seed_tree(&dir, 40);

    let k = key(7);
    let first = value("first", 7);
    let second = value("second", 7);
    let third = value("third", 7);
    oracle.insert(k.clone(), third.clone());

    let ops = vec![
        Mutation::Put(k.clone(), first),
        Mutation::Put(key(8), value("other", 8)),
        Mutation::Put(k.clone(), second),
        Mutation::Put(k.clone(), third),
    ];
    oracle.insert(key(8), value("other", 8));

    let count = tree.batch(&ops).expect("replacement batch");
    assert_eq!(count, oracle.len());
    assert_matches_oracle(&mut tree, &oracle);
    assert_eq!(tree.get(&k).expect("get"), Some(value("third", 7)));

    drop(tree);
    let mut reopened = PersistentBTree::open(dir.pages(), dir.manifest()).expect("reopen");
    assert_matches_oracle(&mut reopened, &oracle);
}

/// A batch mixing a replacement with an insertion must fall back to the full
/// rebuild and still produce the correct state.
#[test]
fn insertion_in_batch_falls_back_to_full_rebuild() {
    let dir = TempDir::new("insert-fallback");
    let (mut tree, mut oracle) = seed_tree(&dir, 30);

    let existing = key(5);
    let new_key = key(1000);
    let new_value = value("inserted", 1000);
    oracle.insert(existing.clone(), value("replaced", 5));
    oracle.insert(new_key.clone(), new_value.clone());

    let ops = vec![
        Mutation::Put(existing, value("replaced", 5)),
        Mutation::Put(new_key.clone(), new_value),
    ];
    let count = tree.batch(&ops).expect("mixed batch");
    assert_eq!(count, oracle.len());
    assert_matches_oracle(&mut tree, &oracle);

    drop(tree);
    let mut reopened = PersistentBTree::open(dir.pages(), dir.manifest()).expect("reopen");
    assert_matches_oracle(&mut reopened, &oracle);
}

/// A batch mixing a replacement with a delete must fall back to the full
/// rebuild and still produce the correct state.
#[test]
fn delete_in_batch_falls_back_to_full_rebuild() {
    let dir = TempDir::new("delete-fallback");
    let (mut tree, mut oracle) = seed_tree(&dir, 30);

    let existing = key(5);
    let removed = key(6);
    oracle.insert(existing.clone(), value("replaced", 5));
    oracle.remove(&removed);

    let ops = vec![
        Mutation::Put(existing, value("replaced", 5)),
        Mutation::Delete(removed),
    ];
    let count = tree.batch(&ops).expect("mixed batch");
    assert_eq!(count, oracle.len());
    assert_matches_oracle(&mut tree, &oracle);

    drop(tree);
    let mut reopened = PersistentBTree::open(dir.pages(), dir.manifest()).expect("reopen");
    assert_matches_oracle(&mut reopened, &oracle);
}

/// A replacement whose new value no longer fits in its leaf must fall back to
/// the size-aware rebuild rather than corrupting the page.
#[test]
fn oversized_replacement_falls_back_to_full_rebuild() {
    let dir = TempDir::new("overflow-fallback");
    let (mut tree, mut oracle) = seed_tree(&dir, 20);

    let target = key(10);
    let big = vec![b'x'; 3000];
    oracle.insert(target.clone(), big.clone());

    let count = tree.batch(&[Mutation::Put(target.clone(), big.clone())])
        .expect("oversized replacement");
    assert_eq!(count, oracle.len());
    assert_matches_oracle(&mut tree, &oracle);
    assert_eq!(tree.get(&target).expect("get"), Some(big));

    drop(tree);
    let mut reopened = PersistentBTree::open(dir.pages(), dir.manifest()).expect("reopen");
    assert_matches_oracle(&mut reopened, &oracle);
}

/// A replacement batch must append fewer pages than a full rebuild of the
/// same tree. Compare the page-file growth of both paths.
#[test]
fn replacement_batch_appends_fewer_pages_than_full_rebuild() {
    let count = 200usize;
    let targets = [0usize, 40, 80, 120, 160, 199];

    let shared_dir = TempDir::new("page-count-shared");
    let (mut shared_tree, _) = seed_tree(&shared_dir, count);
    let shared_before = page_file_len(&shared_dir);
    let shared_ops: Vec<Mutation> = targets
        .iter()
        .map(|&i| Mutation::Put(key(i), value("shared", i)))
        .collect();
    shared_tree.batch(&shared_ops).expect("shared batch");
    let shared_growth = page_file_len(&shared_dir) - shared_before;

    let rebuild_dir = TempDir::new("page-count-rebuild");
    let (mut rebuild_tree, _) = seed_tree(&rebuild_dir, count);
    let rebuild_before = page_file_len(&rebuild_dir);
    // A delete forces the full rebuild path for the same number of edits.
    let mut rebuild_ops: Vec<Mutation> = targets
        .iter()
        .map(|&i| Mutation::Put(key(i), value("shared", i)))
        .collect();
    rebuild_ops.push(Mutation::Delete(key(count + 1)));
    rebuild_tree.batch(&rebuild_ops).expect("rebuild batch");
    let rebuild_growth = page_file_len(&rebuild_dir) - rebuild_before;

    assert!(
        shared_growth < rebuild_growth,
        "shared replacement path appended {} bytes, full rebuild appended {} bytes",
        shared_growth,
        rebuild_growth
    );
}
