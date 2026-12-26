//! TASK-155: bounded copy-on-write path for delete-only batches.

use opdb_core::btree_manifest::{CommitBoundary, RootPublisher};
use opdb_core::btree_persistent::{Mutation, PersistentBTree};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("opdb_task155_{}_{}_{}", tag, std::process::id(), n));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn paths(dir: &PathBuf) -> (PathBuf, PathBuf) {
    (dir.join("pages.btree"), dir.join("root.manifest"))
}

fn key(i: usize) -> Vec<u8> { format!("key-{:05}", i).into_bytes() }
fn value(i: usize) -> Vec<u8> { format!("value-{:05}-payload", i).into_bytes() }

fn build_tree(btree: &mut PersistentBTree, count: usize) -> BTreeMap<Vec<u8>, Vec<u8>> {
    let mut model = BTreeMap::new();
    for i in 0..count {
        let k = key(i);
        let v = value(i);
        model.insert(k.clone(), v.clone());
        btree.batch(&[Mutation::Put(k, v)]).expect("insert into tree");
    }
    model
}

fn assert_entries_match(btree: &mut PersistentBTree, model: &BTreeMap<Vec<u8>, Vec<u8>>) {
    let expected: Vec<(Vec<u8>, Vec<u8>)> = model.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    let actual = btree.entries().expect("entries");
    assert_eq!(actual, expected, "entries must equal BTreeMap model");
}

#[test]
fn delete_only_batch_uses_bounded_cow_path() {
    let dir = temp_dir("cow");
    let (page_path, manifest_path) = paths(&dir);
    let mut btree = PersistentBTree::create(&page_path, &manifest_path).expect("create");
    let count = 40usize;
    let mut model = build_tree(&mut btree, count);
    assert_eq!(model.len(), count);

    let generation_before = btree.generation();
    assert_eq!(btree.entries().expect("entries before").len(), count);

    // Delete a slice of keys all in the first leaf (leaf holds keys 0..6).
    let deleted: Vec<Vec<u8>> = vec![key(0), key(1), key(2)];
    let ops: Vec<Mutation> = deleted.iter().cloned().map(Mutation::Delete).collect();
    let committed = btree.batch(&ops).expect("delete-only batch");
    assert_eq!(committed, count - deleted.len(), "committed length");
    for k in &deleted {
        assert_eq!(btree.get(k).expect("get deleted"), None, "deleted key absent");
        model.remove(k);
    }
    assert_entries_match(&mut btree, &model);
    assert_eq!(btree.generation(), generation_before + 1, "generation increments by exactly one");

    drop(btree);
    let mut reopened = PersistentBTree::open(&page_path, &manifest_path).expect("reopen");
    assert_entries_match(&mut reopened, &model);
    assert_eq!(reopened.generation(), generation_before + 1);
    drop(reopened);

    // COW path: delete two keys from the same leaf, then compare page_file_reads
    // with a full-tree rebuild baseline on an identical tree.
    let mut cow = PersistentBTree::open(&page_path, &manifest_path).expect("open for cow");
    let cow_deleted: Vec<Vec<u8>> = vec![key(3), key(4)];
    let cow_ops: Vec<Mutation> = cow_deleted.iter().cloned().map(Mutation::Delete).collect();
    let reads_before = cow.page_cache_stats().page_file_reads;
    let cow_committed = cow.batch(&cow_ops).expect("cow delete batch");
    let reads_during = cow.page_cache_stats().page_file_reads - reads_before;
    for k in &cow_deleted { model.remove(k); }
    assert_eq!(cow_committed, model.len());
    assert_entries_match(&mut cow, &model);

    let base_dir = temp_dir("baseline");
    let (base_page, base_manifest) = paths(&base_dir);
    let mut baseline = PersistentBTree::create(&base_page, &base_manifest).expect("create baseline");
    let _baseline_model = build_tree(&mut baseline, count);
    let base_reads_before = baseline.page_cache_stats().page_file_reads;
    let mut rebuild_ops: Vec<Mutation> = cow_deleted.iter().cloned().map(Mutation::Delete).collect();
    rebuild_ops.push(Mutation::Put(key(count + 1), value(count + 1)));
    baseline.batch(&rebuild_ops).expect("baseline rebuild");
    let baseline_reads = baseline.page_cache_stats().page_file_reads - base_reads_before;
    let depth_bound = 2 * 4 + 2;
    assert!(reads_during <= depth_bound, "COW page_file_reads {} must be bounded by {}", reads_during, depth_bound);
    assert!(reads_during < baseline_reads, "COW reads {} should be below full-tree rebuild baseline {}", reads_during, baseline_reads);

    // A delete-only batch of absent keys is a no-op.
    let gen_before_noop = cow.generation();
    let len_before_noop = model.len();
    let noop_committed = cow.batch(&[Mutation::Delete(b"key-absent-zzz".to_vec())]).expect("absent delete no-op");
    assert_eq!(noop_committed, len_before_noop, "no-op committed length");
    assert_eq!(cow.generation(), gen_before_noop, "no-op generation unchanged");
    assert_entries_match(&mut cow, &model);

    // Mixed existing/missing deletes fail without changing the tree.
    let gen_before_fail = cow.generation();
    let fail_result = cow.batch(&[Mutation::Delete(key(5)), Mutation::Delete(b"key-missing-qqq".to_vec())]);
    assert!(fail_result.is_err(), "mixed existing/missing delete must fail");
    assert_eq!(cow.generation(), gen_before_fail, "generation unchanged on error");
    assert_entries_match(&mut cow, &model);

    // Oversized key fails validation before any page is appended.
    let gen_before_oversized = cow.generation();
    assert!(cow.batch(&[Mutation::Put(vec![b'x'; 70_000], b"v".to_vec())]).is_err());
    assert_eq!(cow.generation(), gen_before_oversized, "generation unchanged");
    assert_entries_match(&mut cow, &model);

    // Hook failure at PagesWritten leaves the previously published root readable.
    let gen_before_hook = cow.generation();
    let hook_result = cow.batch_with_hook(&[Mutation::Delete(key(6))], |boundary| {
        if boundary == CommitBoundary::PagesWritten {
            Err(std::io::Error::new(std::io::ErrorKind::Other, "injected failure at PagesWritten"))
        } else { Ok(()) }
    });
    assert!(hook_result.is_err(), "hook failure must surface");
    assert_eq!(cow.generation(), gen_before_hook, "generation unchanged after hook failure");
    assert!(cow.entries().is_err(), "poisoned handle must fail");
    drop(cow);
    let mut after_failure = PersistentBTree::open(&page_path, &manifest_path).expect("reopen after hook failure");
    assert_entries_match(&mut after_failure, &model);
    assert_eq!(after_failure.generation(), gen_before_hook);

    drop(after_failure);
    let (_publisher, row_count) = RootPublisher::open_with_row_count(&page_path, &manifest_path).expect("open_with_row_count");
    assert_eq!(row_count, model.len(), "row count matches model");
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&base_dir);
}
