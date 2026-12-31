//! TASK-187: PersistentBTree::batch_with_page_count reports pages read per
//! batch through public APIs only, matching batch semantics and state.

use opdb_core::btree_persistent::{Mutation, PersistentBTree, PersistentError};
use opdb_core::btree_manifest::CommitBoundary;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let unique = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "opdb_task_187_{}_{}_{}",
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

fn key(index: usize) -> Vec<u8> {
    format!("key-{:04}", index).into_bytes()
}

fn value(index: usize) -> Vec<u8> {
    format!("value-{:04}", index).into_bytes()
}

fn put(index: usize) -> Mutation {
    Mutation::Put(key(index), value(index))
}

/// Builds a tree with enough keys to span at least two levels: a single leaf
/// holds at most 8 entries, so 40 keys force a branch root over leaves.
fn build_tree(dir: &TempDir, count: usize) -> PersistentBTree {
    let mut tree = PersistentBTree::create(dir.page_path(), dir.manifest_path())
        .expect("create persistent tree");
    let ops: Vec<Mutation> = (0..count).map(put).collect();
    let applied = tree.batch(&ops).expect("seed batch");
    assert_eq!(applied, count, "seed batch applies every key");
    tree
}

fn oracle_entries(oracle: &BTreeMap<Vec<u8>, Vec<u8>>) -> Vec<(Vec<u8>, Vec<u8>)> {
    oracle
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

#[test]
fn batch_with_page_count_reports_reads_and_matches_batch() {
    let dir = TempDir::new("counts");
    let mut tree = build_tree(&dir, 40);

    let mut oracle = BTreeMap::new();
    for index in 0..40 {
        oracle.insert(key(index), value(index));
    }
    assert_eq!(tree.entries().expect("entries"), oracle_entries(&oracle));

    // (a) Empty batch: no pages read, applied count is the committed length.
    let (applied, pages) = tree
        .batch_with_page_count(&[])
        .expect("empty batch");
    assert_eq!(applied, 40, "empty batch reports committed length");
    assert_eq!(pages, 0, "empty batch reads no pages");
    assert_eq!(tree.entries().expect("entries"), oracle_entries(&oracle));

    // (b) Single-key batch on a key present in the root page. The root of a
    // two-level tree stores separator keys, so key(8) is a root entry.
    let root_key = key(8);
    let root_value = b"root-replacement".to_vec();
    let single = [Mutation::Put(root_key.clone(), root_value.clone())];
    let (applied_single, pages_single) = tree
        .batch_with_page_count(&single)
        .expect("single-key batch");
    assert_eq!(applied_single, 40, "replacement keeps key count");
    assert!(
        pages_single > 0,
        "non-empty batch on a non-empty tree reads at least one page"
    );
    oracle.insert(root_key, root_value);
    assert_eq!(tree.entries().expect("entries"), oracle_entries(&oracle));

    // (c) Multi-key batch spanning leaves: keys from several leaf subtrees.
    let spanning: Vec<Mutation> = [1usize, 12, 25, 38]
        .iter()
        .map(|index| Mutation::Put(key(*index), format!("span-{}", index).into_bytes()))
        .collect();
    let (applied_span, pages_span) = tree
        .batch_with_page_count(&spanning)
        .expect("spanning batch");
    assert_eq!(applied_span, 40, "spanning replacements keep key count");
    assert!(
        pages_span > 0,
        "non-empty batch on a non-empty tree reads at least one page"
    );
    assert!(
        pages_single < pages_span,
        "root-only batch ({} pages) must read fewer pages than a batch spanning leaves ({} pages)",
        pages_single,
        pages_span
    );
    for index in [1usize, 12, 25, 38] {
        oracle.insert(key(index), format!("span-{}", index).into_bytes());
    }
    assert_eq!(tree.entries().expect("entries"), oracle_entries(&oracle));

    // (d) Duplicate key in one batch. The existing batch contract accepts
    // repeated keys (last mutation wins), so batch_with_page_count must agree
    // with batch on the applied count, generation and committed state rather
    // than inventing a duplicate-key error.
    let duplicate = [Mutation::Delete(key(3)), Mutation::Delete(key(3))];
    let (applied_dup, pages_dup) = tree
        .batch_with_page_count(&duplicate)
        .expect("duplicate delete batch succeeds like batch");
    assert_eq!(applied_dup, 39, "duplicate delete removes the key once");
    assert!(pages_dup > 0, "non-empty duplicate batch reads pages");
    oracle.remove(&key(3));
    assert_eq!(tree.entries().expect("entries"), oracle_entries(&oracle));
    assert_eq!(tree.get(&key(3)).expect("get deleted key"), None);

    // A genuinely rejected batch (record too large) must fail identically and
    // leave the store usable and unpoisoned.
    let oversized = [Mutation::Put(key(3), vec![0u8; 8192])];
    let count_error = tree
        .batch_with_page_count(&oversized)
        .expect_err("oversized record batch must fail");
    let batch_error = tree
        .batch(&oversized)
        .expect_err("oversized record batch must fail");
    assert_eq!(
        std::mem::discriminant(&count_error),
        std::mem::discriminant(&batch_error),
        "batch_with_page_count returns the same error kind as batch"
    );
    assert!(
        matches!(count_error, PersistentError::RecordTooLarge),
        "oversized record batch reports RecordTooLarge"
    );
    assert_eq!(
        tree.entries().expect("entries after failed batches"),
        oracle_entries(&oracle),
        "failed batches leave committed state unchanged"
    );

    // Reopen after the new call shows the same entries as the oracle.
    drop(tree);
    let mut reopened = PersistentBTree::open(dir.page_path(), dir.manifest_path())
        .expect("reopen persistent tree");
    assert_eq!(
        reopened.entries().expect("reopened entries"),
        oracle_entries(&oracle),
        "reopen after batch_with_page_count matches the oracle"
    );
}

#[test]
fn batch_with_page_count_and_batch_produce_identical_state_and_generation() {
    let dir_count = TempDir::new("count_side");
    let dir_batch = TempDir::new("batch_side");
    let mut counted = build_tree(&dir_count, 40);
    let mut plain = build_tree(&dir_batch, 40);

    let mut oracle = BTreeMap::new();
    for index in 0..40 {
        oracle.insert(key(index), value(index));
    }

    let sequence: Vec<Vec<Mutation>> = vec![
        vec![],
        vec![Mutation::Put(key(8), b"root".to_vec())],
        vec![
            Mutation::Put(key(1), b"a".to_vec()),
            Mutation::Put(key(12), b"b".to_vec()),
            Mutation::Put(key(25), b"c".to_vec()),
            Mutation::Put(key(38), b"d".to_vec()),
        ],
        vec![Mutation::Delete(key(5)), Mutation::Delete(key(30))],
        vec![Mutation::Put(key(7), b"new".to_vec()), Mutation::Delete(key(7))],
        vec![Mutation::Put(key(50), b"inserted".to_vec())],
        vec![Mutation::Delete(key(9)), Mutation::Delete(key(9))],
    ];

    for (step, ops) in sequence.iter().enumerate() {
        let (applied, pages) = counted
            .batch_with_page_count(ops)
            .unwrap_or_else(|error| panic!("counted step {} failed: {:?}", step, error));
        let plain_applied = plain
            .batch(ops)
            .unwrap_or_else(|error| panic!("plain step {} failed: {:?}", step, error));
        assert_eq!(applied, plain_applied, "step {} applied count", step);
        if ops.is_empty() {
            assert_eq!(pages, 0, "step {} empty batch reads no pages", step);
        } else {
            assert!(pages > 0, "step {} non-empty batch reads pages", step);
        }
        assert_eq!(
            counted.generation(),
            plain.generation(),
            "step {} generation matches",
            step
        );
        assert_eq!(
            counted.entries().expect("counted entries"),
            plain.entries().expect("plain entries"),
            "step {} entries match",
            step
        );

        // Independent oracle applies the same sequential semantics.
        for op in ops {
            match op {
                Mutation::Put(k, v) => {
                    oracle.insert(k.clone(), v.clone());
                }
                Mutation::Delete(k) => {
                    oracle.remove(k);
                }
            }
        }
        assert_eq!(
            counted.entries().expect("counted entries"),
            oracle_entries(&oracle),
            "step {} matches oracle",
            step
        );
    }

    drop(counted);
    drop(plain);
    let mut reopened_counted = PersistentBTree::open(dir_count.page_path(), dir_count.manifest_path())
        .expect("reopen counted tree");
    let mut reopened_plain = PersistentBTree::open(dir_batch.page_path(), dir_batch.manifest_path())
        .expect("reopen plain tree");
    assert_eq!(
        reopened_counted.entries().expect("reopened counted entries"),
        reopened_plain.entries().expect("reopened plain entries"),
        "reopen after both paths shows identical entries"
    );
    assert_eq!(
        reopened_counted.entries().expect("reopened counted entries"),
        oracle_entries(&oracle),
        "reopen matches oracle"
    );
}

#[test]
fn batch_with_page_count_reports_poisoned_like_batch() {
    // A storage failure during commit poisons the store. The public
    // batch_with_hook entry point injects that failure without private fields.
    let dir_count = TempDir::new("poison_count");
    let dir_batch = TempDir::new("poison_batch");
    let mut counted = build_tree(&dir_count, 40);
    let mut plain = build_tree(&dir_batch, 40);

    let mut oracle = BTreeMap::new();
    for index in 0..40 {
        oracle.insert(key(index), value(index));
    }

    let injected = [Mutation::Put(key(8), b"poisoned".to_vec())];
    let counted_commit = counted
        .batch_with_hook(&injected, |_boundary: CommitBoundary| {
            Err(std::io::Error::other("injected failure"))
        })
        .expect_err("injected commit failure must fail");
    let plain_commit = plain
        .batch_with_hook(&injected, |_boundary: CommitBoundary| {
            Err(std::io::Error::other("injected failure"))
        })
        .expect_err("injected commit failure must fail");
    assert!(
        matches!(counted_commit, PersistentError::Storage(_)),
        "injected commit failure reports a storage error"
    );
    assert_eq!(
        std::mem::discriminant(&counted_commit),
        std::mem::discriminant(&plain_commit),
        "both trees fail the injected commit the same way"
    );

    // After poisoning, the new entry point must report Poisoned exactly like
    // batch, and must not read pages or change committed state.
    let counted_after = counted
        .batch_with_page_count(&[Mutation::Put(key(1), b"after".to_vec())])
        .expect_err("poisoned store rejects batch_with_page_count");
    let plain_after = plain
        .batch(&[Mutation::Put(key(1), b"after".to_vec())])
        .expect_err("poisoned store rejects batch");
    assert!(
        matches!(counted_after, PersistentError::Poisoned),
        "batch_with_page_count reports Poisoned on a poisoned store"
    );
    assert!(
        matches!(plain_after, PersistentError::Poisoned),
        "batch reports Poisoned on a poisoned store"
    );
    assert_eq!(
        std::mem::discriminant(&counted_after),
        std::mem::discriminant(&plain_after),
        "batch_with_page_count and batch report the same poisoned error kind"
    );

    // An empty batch is also rejected once poisoned, matching batch.
    let counted_empty = counted
        .batch_with_page_count(&[])
        .expect_err("poisoned store rejects empty batch_with_page_count");
    let plain_empty = plain
        .batch(&[])
        .expect_err("poisoned store rejects empty batch");
    assert!(matches!(counted_empty, PersistentError::Poisoned));
    assert!(matches!(plain_empty, PersistentError::Poisoned));

    // The failed commit published nothing: reopen shows the pre-failure state.
    drop(counted);
    drop(plain);
    let mut reopened_counted = PersistentBTree::open(dir_count.page_path(), dir_count.manifest_path())
        .expect("reopen counted tree after poisoning");
    let mut reopened_plain = PersistentBTree::open(dir_batch.page_path(), dir_batch.manifest_path())
        .expect("reopen plain tree after poisoning");
    assert_eq!(
        reopened_counted.entries().expect("reopened counted entries"),
        oracle_entries(&oracle),
        "poisoned counted tree keeps pre-failure committed state"
    );
    assert_eq!(
        reopened_plain.entries().expect("reopened plain entries"),
        oracle_entries(&oracle),
        "poisoned plain tree keeps pre-failure committed state"
    );
}
