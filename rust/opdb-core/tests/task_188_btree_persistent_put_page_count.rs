//! TASK-188: PersistentBTree::put_with_page_count reports the pages read by
//! the pre-write lookup walk. Public APIs only; counts are diagnostic.

use opdb_core::btree_persistent::PersistentBTree;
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
            "opdb_task_188_{}_{}_{}",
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
        self.path.join("manifest.bin")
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

/// Independent oracle: a plain BTreeMap mirrors every committed put.
fn assert_matches_oracle(tree: &mut PersistentBTree, oracle: &BTreeMap<Vec<u8>, Vec<u8>>) {
    let entries = tree.entries().expect("entries");
    let expected: Vec<(Vec<u8>, Vec<u8>)> = oracle
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    assert_eq!(entries, expected, "tree contents must match oracle");
}

#[test]
fn empty_tree_put_reports_zero_pages_and_inserts() {
    let dir = TempDir::new("empty");
    let mut tree = open_tree(&dir);
    let mut oracle = BTreeMap::new();

    assert_eq!(tree.generation(), 1, "fresh tree starts at generation 1");
    assert_eq!(tree.entries().expect("entries"), Vec::new());

    let key = b"alpha".to_vec();
    let value = b"one".to_vec();
    let before = tree.get(&key).expect("get before put");
    assert_eq!(before, None, "empty tree has no previous value");

    let (old, pages) = tree
        .put_with_page_count(key.clone(), value.clone())
        .expect("put into empty tree");
    assert_eq!(old, before, "previous value must match pre-write get");
    assert_eq!(pages, 0, "empty tree reports 0 pages read");
    assert_eq!(tree.generation(), 2, "generation advances by one per put");

    oracle.insert(key.clone(), value.clone());
    assert_eq!(tree.get(&key).expect("get after put"), Some(value));
    assert_matches_oracle(&mut tree, &oracle);
}

#[test]
fn single_leaf_insert_and_overwrite_report_one_page() {
    let dir = TempDir::new("single_leaf");
    let mut tree = open_tree(&dir);
    let mut oracle = BTreeMap::new();

    // First insert into the empty tree: 0 pages, then the tree is one leaf.
    let first_key = b"k1".to_vec();
    let first_value = b"v1".to_vec();
    let (old, pages) = tree
        .put_with_page_count(first_key.clone(), first_value.clone())
        .expect("first put");
    assert_eq!(old, None);
    assert_eq!(pages, 0, "empty tree reports 0 pages");
    assert_eq!(tree.generation(), 2);
    oracle.insert(first_key.clone(), first_value.clone());

    // Missing key in a single-leaf tree: root page only.
    let second_key = b"k2".to_vec();
    let second_value = b"v2".to_vec();
    let before = tree.get(&second_key).expect("get before insert");
    assert_eq!(before, None);
    let (old, pages) = tree
        .put_with_page_count(second_key.clone(), second_value.clone())
        .expect("insert into single leaf");
    assert_eq!(old, before, "previous value must match pre-write get");
    assert_eq!(pages, 1, "single-leaf missing key walks the root page");
    assert_eq!(tree.generation(), 3, "generation advances by one per put");
    oracle.insert(second_key.clone(), second_value.clone());
    assert_eq!(tree.get(&second_key).expect("get"), Some(second_value.clone()));

    // Overwrite of an existing key in the single-leaf tree: root page only.
    let replacement = b"v2-replaced".to_vec();
    let before = tree.get(&second_key).expect("get before overwrite");
    assert_eq!(before, Some(second_value.clone()));
    let (old, pages) = tree
        .put_with_page_count(second_key.clone(), replacement.clone())
        .expect("overwrite in single leaf");
    assert_eq!(old, before, "previous value must match pre-write get");
    assert_eq!(pages, 1, "single-leaf overwrite walks the root page");
    assert_eq!(tree.generation(), 4, "generation advances by one per put");
    oracle.insert(second_key.clone(), replacement.clone());
    assert_eq!(tree.get(&second_key).expect("get"), Some(replacement));
    assert_matches_oracle(&mut tree, &oracle);
}

#[test]
fn multi_level_tree_reports_depth_walked() {
    let dir = TempDir::new("multi_level");
    let mut tree = open_tree(&dir);
    let mut oracle = BTreeMap::new();

    // A leaf holds at most 8 keys, so 9+ keys force at least one branch level.
    let total = 40usize;
    for i in 0..total {
        let key = format!("key-{i:04}").into_bytes();
        let value = format!("value-{i:04}").into_bytes();
        let before = tree.get(&key).expect("get before put");
        let generation_before = tree.generation();
        let (old, pages) = tree
            .put_with_page_count(key.clone(), value.clone())
            .expect("put");
        assert_eq!(old, before, "previous value must match pre-write get");
        assert_eq!(
            tree.generation(),
            generation_before + 1,
            "generation advances by one per put"
        );
        if i == 0 {
            assert_eq!(pages, 0, "first insert into empty tree reports 0 pages");
        } else {
            assert!(pages >= 1, "non-empty tree reads at least the root page");
        }
        oracle.insert(key.clone(), value.clone());
    }
    assert_matches_oracle(&mut tree, &oracle);

    // Probe a key that lives in a grown tree; the walk must descend.
    let probe_key = format!("key-{:04}", total / 2).into_bytes();
    let probe_value = b"probe-replacement".to_vec();
    let before = tree.get(&probe_key).expect("get before overwrite");
    assert!(before.is_some(), "probe key must exist");
    let generation_before = tree.generation();
    let (old, pages) = tree
        .put_with_page_count(probe_key.clone(), probe_value.clone())
        .expect("overwrite in multi-level tree");
    assert_eq!(old, before, "previous value must match pre-write get");
    assert!(
        pages > 1,
        "multi-level lookup must descend past the root, got {pages}"
    );
    assert_eq!(
        tree.generation(),
        generation_before + 1,
        "generation advances by one per put"
    );
    oracle.insert(probe_key.clone(), probe_value.clone());
    assert_eq!(tree.get(&probe_key).expect("get"), Some(probe_value));
    assert_matches_oracle(&mut tree, &oracle);

    // A missing key in the same multi-level tree also descends.
    let missing_key = b"zzzz-missing".to_vec();
    let missing_value = b"inserted".to_vec();
    let before = tree.get(&missing_key).expect("get before insert");
    assert_eq!(before, None);
    let generation_before = tree.generation();
    let (old, pages) = tree
        .put_with_page_count(missing_key.clone(), missing_value.clone())
        .expect("insert into multi-level tree");
    assert_eq!(old, before, "previous value must match pre-write get");
    assert!(
        pages > 1,
        "multi-level missing-key lookup must descend, got {pages}"
    );
    assert_eq!(
        tree.generation(),
        generation_before + 1,
        "generation advances by one per put"
    );
    oracle.insert(missing_key.clone(), missing_value.clone());
    assert_eq!(tree.get(&missing_key).expect("get"), Some(missing_value));
    assert_matches_oracle(&mut tree, &oracle);
}

#[test]
fn put_keeps_signature_and_behavior() {
    let dir = TempDir::new("put_compat");
    let mut tree = open_tree(&dir);

    let key = b"compat".to_vec();
    let first = b"first".to_vec();
    let second = b"second".to_vec();

    let old: Option<Vec<u8>> = tree.put(key.clone(), first.clone()).expect("put insert");
    assert_eq!(old, None);
    assert_eq!(tree.get(&key).expect("get"), Some(first.clone()));

    let old: Option<Vec<u8>> = tree.put(key.clone(), second.clone()).expect("put replace");
    assert_eq!(old, Some(first));
    assert_eq!(tree.get(&key).expect("get"), Some(second));
}
