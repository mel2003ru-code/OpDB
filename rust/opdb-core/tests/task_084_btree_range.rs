#![cfg(unix)]
//! Independent ordered-map oracle for bounded on-disk B-tree traversal.
use opdb_core::btree_persistent::{Mutation, PersistentBTree, PersistentError};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "opdb-task084-{}-{n}", std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn pages(&self) -> PathBuf { self.0.join("pages") }
    fn root(&self) -> PathBuf { self.0.join("root") }
}
impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn check_range(
    tree: &mut PersistentBTree,
    model: &BTreeMap<Vec<u8>, Vec<u8>>,
    lower: Option<&[u8]>,
    upper: Option<&[u8]>,
) {
    let expected: Vec<_> = model.iter()
        .filter(|(k, _)| lower.is_none_or(|lo| k.as_slice() >= lo)
            && upper.is_none_or(|hi| k.as_slice() <= hi))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    assert_eq!(tree.range(lower, upper).unwrap(), expected,
        "range lower={lower:?}, upper={upper:?}");
}

#[test]
fn bounded_range_matches_independent_map_before_and_after_reopen() {
    let f = Fixture::new();
    let mut tree = PersistentBTree::create(f.pages(), f.root()).unwrap();
    let mut model = BTreeMap::<Vec<u8>, Vec<u8>>::new();
    let mut writes = vec![Mutation::Put(vec![], vec![0])];
    model.insert(vec![], vec![0]);
    // 240 keys force multiple internal and leaf pages, with binary boundaries.
    for i in 0..240u16 {
        let k = i.to_be_bytes().to_vec();
        let v = vec![(i & 255) as u8, (i >> 1) as u8];
        writes.push(Mutation::Put(k.clone(), v.clone()));
        model.insert(k, v);
    }
    tree.batch(&writes).unwrap();
    let boundaries: Vec<Option<Vec<u8>>> = vec![
        None, Some(vec![]), Some(vec![0]), Some(vec![0, 0]),
        Some(vec![0, 1]), Some(vec![0, 7]), Some(vec![0, 64]),
        Some(vec![0, 127]), Some(vec![0, 128]), Some(vec![0, 239]),
        Some(vec![0, 240]), Some(vec![1]), Some(vec![255]),
    ];
    for pass in 0..2 {
        for low in &boundaries {
            for high in &boundaries {
                check_range(&mut tree, &model, low.as_deref(), high.as_deref());
            }
        }
        // Check a separate selection of exact and near-miss narrow intervals.
        for n in (0..240u16).step_by(7) {
            let from = n.to_be_bytes();
            let to = n.saturating_add(3).to_be_bytes();
            check_range(&mut tree, &model, Some(&from), Some(&to));
        }
        if pass == 0 {
            drop(tree);
            tree = PersistentBTree::open(f.pages(), f.root()).unwrap();
        }
    }
}

#[test]
fn corruption_on_visited_page_poisoned_instead_of_returning_partial_range() {
    let f = Fixture::new();
    let mut tree = PersistentBTree::create(f.pages(), f.root()).unwrap();
    tree.batch(&(0..90u8).map(|i| Mutation::Put(vec![i], vec![i ^ 0x55]))
        .collect::<Vec<_>>()).unwrap();
    // Latest root is the final appended immutable page.
    let len = fs::metadata(f.pages()).unwrap().len();
    let mut file = OpenOptions::new().write(true).open(f.pages()).unwrap();
    file.seek(SeekFrom::Start(len - 4096 + 40)).unwrap();
    file.write_all(&[0xAA]).unwrap();
    file.sync_all().unwrap();
    assert!(tree.range(Some(&[5]), Some(&[10])).is_err());
    assert!(matches!(tree.get(&[5]), Err(PersistentError::Poisoned)));
}
