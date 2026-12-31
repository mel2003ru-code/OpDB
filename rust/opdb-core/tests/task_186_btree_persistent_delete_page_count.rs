//! TASK-186: PersistentBTree::delete_with_page_count reports lookup page reads.

use opdb_core::btree_persistent::{PersistentBTree, PersistentError};
use std::collections::BTreeMap;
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
            "opdb_task_186_{}_{}_{}",
            label,
            std::process::id(),
            unique
        ));
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn page_path(&self) -> PathBuf {
        self.path.join("pages.btree")
    }

    fn manifest_path(&self) -> PathBuf {
        self.path.join("manifest.json")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn open_tree(dir: &TempDir) -> PersistentBTree {
    PersistentBTree::create(dir.page_path(), dir.manifest_path()).expect("create tree")
}

fn snapshot(tree: &mut PersistentBTree) -> BTreeMap<Vec<u8>, Vec<u8>> {
    tree.entries()
        .expect("entries")
        .into_iter()
        .collect::<BTreeMap<_, _>>()
}

fn key(index: usize) -> Vec<u8> {
    format!("key-{:04}", index).into_bytes()
}

fn value(index: usize) -> Vec<u8> {
    format!("value-{:04}", index).into_bytes()
}

#[test]
fn empty_tree_delete_reports_zero_pages() {
    let dir = TempDir::new("empty");
    let mut tree = open_tree(&dir);

    let (old, pages) = tree
        .delete_with_page_count(b"absent")
        .expect("delete on empty tree");

    assert_eq!(old, None);
    assert_eq!(pages, 0);
    assert_eq!(tree.generation(), 1);
    assert!(snapshot(&mut tree).is_empty());
}

#[test]
fn present_and_absent_delete_counts_are_consistent() {
    let dir = TempDir::new("counts");
    let mut tree = open_tree(&dir);

    let mut ops = Vec::new();
    for index in 0..200usize {
        ops.push(opdb_core::btree_persistent::Mutation::Put(
            key(index),
            value(index),
        ));
    }
    tree.batch(&ops).expect("insert 200 keys");
    assert_eq!(snapshot(&mut tree).len(), 200);

    let present = key(100);
    let (old, present_pages) = tree
        .delete_with_page_count(&present)
        .expect("delete present key");
    assert_eq!(old, Some(value(100)));
    assert!(present_pages >= 1, "present delete read {present_pages} pages");
    assert_eq!(tree.get(&present).expect("get after delete"), None);

    let absent = b"key-9999".to_vec();
    let (old, absent_pages) = tree
        .delete_with_page_count(&absent)
        .expect("delete absent key");
    assert_eq!(old, None);
    assert!(absent_pages >= 1, "absent delete read {absent_pages} pages");
    assert!(
        present_pages <= absent_pages + 1,
        "present count {present_pages} should be <= absent count {absent_pages} + 1"
    );
}

#[test]
fn absent_delete_leaves_generation_entries_and_snapshot_unchanged() {
    let dir = TempDir::new("absent");
    let mut tree = open_tree(&dir);

    let mut ops = Vec::new();
    for index in 0..200usize {
        ops.push(opdb_core::btree_persistent::Mutation::Put(
            key(index),
            value(index),
        ));
    }
    tree.batch(&ops).expect("insert 200 keys");

    let generation_before = tree.generation();
    let entries_before = tree.entries().expect("entries before");
    let snapshot_before: BTreeMap<Vec<u8>, Vec<u8>> = entries_before.iter().cloned().collect();

    let (old, pages) = tree
        .delete_with_page_count(b"key-9999")
        .expect("delete absent key");

    assert_eq!(old, None);
    assert!(pages >= 1);
    assert_eq!(tree.generation(), generation_before);
    assert_eq!(tree.entries().expect("entries after"), entries_before);
    assert_eq!(snapshot(&mut tree), snapshot_before);
}

#[test]
fn deleting_same_key_twice_returns_some_then_none() {
    let dir = TempDir::new("twice");
    let mut tree = open_tree(&dir);

    let mut ops = Vec::new();
    for index in 0..200usize {
        ops.push(opdb_core::btree_persistent::Mutation::Put(
            key(index),
            value(index),
        ));
    }
    tree.batch(&ops).expect("insert 200 keys");

    let target = key(42);
    let (first, first_pages) = tree
        .delete_with_page_count(&target)
        .expect("first delete");
    assert_eq!(first, Some(value(42)));
    assert!(first_pages >= 1);

    let (second, second_pages) = tree
        .delete_with_page_count(&target)
        .expect("second delete");
    assert_eq!(second, None);
    assert!(second_pages >= 1);
    assert_eq!(tree.get(&target).expect("get after second delete"), None);
}

#[test]
fn poisoned_tree_delete_returns_error() {
    let dir = TempDir::new("poisoned");
    let mut tree = open_tree(&dir);

    let mut ops = Vec::new();
    for index in 0..200usize {
        ops.push(opdb_core::btree_persistent::Mutation::Put(
            key(index),
            value(index),
        ));
    }
    tree.batch(&ops).expect("insert 200 keys");

    // A failing commit hook poisons the tree after the publish boundary.
    let result = tree.batch_with_hook(
        &[opdb_core::btree_persistent::Mutation::Put(
            b"poison-key".to_vec(),
            b"poison-value".to_vec(),
        )],
        |_| Err(std::io::Error::other("injected failure")),
    );
    assert!(result.is_err(), "injected failure must surface");

    let error = tree
        .delete_with_page_count(&key(7))
        .expect_err("poisoned tree must reject delete");
    assert!(
        matches!(error, PersistentError::Poisoned),
        "expected Poisoned, got {error:?}"
    );
}
