#![cfg(unix)]
// TASK-084: independently computed BTreeMap oracle, inclusive byte bounds,
// persistence and observed page-read reduction without changing durability.
use opdb_core::btree_persistent::{Mutation, PersistentBTree};
use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture(std::path::PathBuf);
impl Fixture {
    fn new() -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "opdb-task084-{}-{n}", std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn pages(&self) -> std::path::PathBuf { self.0.join("pages") }
    fn manifest(&self) -> std::path::PathBuf { self.0.join("root") }
}
impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn model_range(
    model: &BTreeMap<Vec<u8>, Vec<u8>>,
    lo: Option<&[u8]>, hi: Option<&[u8]>,
) -> Vec<(Vec<u8>, Vec<u8>)> {
    model.iter()
        .filter(|(k, _)| {
            lo.is_none_or(|a| k.as_slice() >= a)
                && hi.is_none_or(|b| k.as_slice() <= b)
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

fn model() -> BTreeMap<Vec<u8>, Vec<u8>> {
    let mut result = BTreeMap::new();
    result.insert(Vec::new(), vec![]);
    result.insert(vec![0], vec![7]);
    result.insert(vec![255], vec![9, 0]);
    for i in 0..180u16 {
        let key = vec![0x40, (i >> 8) as u8, i as u8];
        let value = vec![(i as u8).wrapping_mul(3), 0xFF];
        result.insert(key, value);
    }
    result
}

#[test]
fn narrow_inclusive_range_matches_btreemap_and_reads_fewer_pages() {
    let f = Fixture::new();
    let mut tree = PersistentBTree::create(f.pages(), f.manifest()).unwrap();
    let expected = model();
    let batch: Vec<_> = expected.iter()
        .map(|(k, v)| Mutation::Put(k.clone(), v.clone())).collect();
    tree.batch(&batch).unwrap();
    drop(tree);
    let mut tree = PersistentBTree::open(f.pages(), f.manifest()).unwrap();

    let (everything, full_visits) = tree.range_with_page_count(None, None).unwrap();
    assert_eq!(everything, model_range(&expected, None, None));
    assert!(full_visits > 6, "must have a multi-level disk tree");

    let bounds = [
        (None, Some(vec![0])),
        (Some(vec![]), Some(vec![])),
        (Some(vec![0]), Some(vec![0])),
        (Some(vec![0x40, 0, 7]), Some(vec![0x40, 0, 7])),
        (Some(vec![0x40, 0, 20]), Some(vec![0x40, 0, 28])),
        (Some(vec![0x40, 0, 33]), Some(vec![0x40, 0, 32])),
        (Some(vec![0x40, 0, 180]), Some(vec![0x40, 0, 190])),
        (Some(vec![255]), None),
        (Some(vec![255]), Some(vec![255])),
        (None, None),
        (Some(vec![255, 0]), None),
    ];
    let mut strict_savings = 0;
    for (lo, hi) in bounds {
        let oracle = model_range(&expected, lo.as_deref(), hi.as_deref());
        let (actual, reads) = tree.range_with_page_count(lo.as_deref(), hi.as_deref()).unwrap();
        assert_eq!(actual, oracle, "bounds {lo:?}..{hi:?}");
        assert_eq!(tree.range(lo.as_deref(), hi.as_deref()).unwrap(), oracle);
        assert!(reads <= full_visits);
        if reads < full_visits { strict_savings += 1; }
    }
    assert!(strict_savings >= 7, "narrow scans must prune real page reads");

    let (_, point_visits) = tree.range_with_page_count(
        Some(&[0x40, 0, 77]), Some(&[0x40, 0, 77])
    ).unwrap();
    assert!(point_visits * 2 < full_visits,
        "point-sized bounds should skip the majority of pages");
}

#[test]
fn range_pruning_survives_cow_rebuild_delete_and_restart() {
    let f = Fixture::new();
    let mut tree = PersistentBTree::create(f.pages(), f.manifest()).unwrap();
    let mut expected = model();
    let initial: Vec<_> = expected.iter()
        .map(|(k, v)| Mutation::Put(k.clone(), v.clone())).collect();
    tree.batch(&initial).unwrap();
    let saved_pages = fs::read(f.pages()).unwrap();

    let mut batch = Vec::new();
    for i in (0..180u16).step_by(4) {
        let key = vec![0x40, (i >> 8) as u8, i as u8];
        expected.remove(&key);
        batch.push(Mutation::Delete(key));
    }
    expected.insert(vec![0x40, 0, 77], vec![0xAA, 0xBB]);
    batch.push(Mutation::Put(vec![0x40, 0, 77], vec![0xAA, 0xBB]));
    tree.batch(&batch).unwrap();
    assert!(fs::read(f.pages()).unwrap().starts_with(&saved_pages),
        "range optimization must not rewrite committed bytes");
    drop(tree);
    let mut reopened = PersistentBTree::open(f.pages(), f.manifest()).unwrap();
    for i in 0..180u16 {
        let key = vec![0x40, (i >> 8) as u8, i as u8];
        let oracle = model_range(&expected, Some(&key), Some(&key));
        assert_eq!(reopened.range(Some(&key), Some(&key)).unwrap(), oracle);
    }
    let lower = vec![0x40, 0, 22];
    let upper = vec![0x40, 0, 102];
    assert_eq!(reopened.range(Some(&lower), Some(&upper)).unwrap(),
               model_range(&expected, Some(&lower), Some(&upper)));
}

#[test]
fn empty_tree_and_reversed_binary_bounds_use_no_unnecessary_reads() {
    let f = Fixture::new();
    let mut tree = PersistentBTree::create(f.pages(), f.manifest()).unwrap();
    assert_eq!(tree.range_with_page_count(Some(&[1]), Some(&[0])).unwrap(),
               (Vec::new(), 0));
    let (rows, visits) = tree.range_with_page_count(None, None).unwrap();
    assert!(rows.is_empty());
    assert_eq!(visits, 1, "empty tree is a single root leaf");
}
