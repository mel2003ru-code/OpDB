#![cfg(unix)]
// Separately authored correctness oracle for TASK-083. Must run against
// exactly the pull-request HEAD in a review-only branch.
use opdb_core::btree_persistent::{Mutation, PersistentBTree};
use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
static N: AtomicU64 = AtomicU64::new(0);

#[test]
fn independent_fifteen_2500_byte_records_force_deeper_balanced_tree() {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let home = std::env::temp_dir().join(format!(
        "opdb-task083-review-large-{}-{n}", std::process::id()
    ));
    fs::create_dir(&home).unwrap();
    let pages = home.join("pages");
    let manifest = home.join("manifest");
    let mut store = PersistentBTree::create(&pages, &manifest).unwrap();
    let mut oracle = BTreeMap::new();
    let mut operations = Vec::new();
    for i in 0..15u8 {
        let key = vec![i, 0, 0xff];
        let value = vec![i.wrapping_mul(13); 2500];
        oracle.insert(key.clone(), value.clone());
        operations.push(Mutation::Put(key, value));
    }
    assert_eq!(store.batch(&operations).unwrap(), oracle.len());
    drop(store);
    let mut store = PersistentBTree::open(&pages, &manifest).unwrap();
    let expected: Vec<_> = oracle.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    assert_eq!(store.entries().unwrap(), expected);
    for (key, value) in oracle {
        assert_eq!(store.get(&key).unwrap(), Some(value));
    }
    drop(store);
    fs::remove_dir_all(&home).unwrap();
}

#[test]
fn independent_mixed_large_values_after_reopen() {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let home = std::env::temp_dir().join(format!(
        "opdb-task083-review-mixed-{}-{n}", std::process::id()
    ));
    fs::create_dir(&home).unwrap();
    let pages = home.join("pages");
    let manifest = home.join("manifest");
    let mut store = PersistentBTree::create(&pages, &manifest).unwrap();
    let mut model = BTreeMap::new();
    let mut state = 0xCFF0_EEA5_81D5_4723u64;
    let mut operations = Vec::new();
    for i in 0..32u8 {
        state ^= state << 7;
        state ^= state >> 9;
        state ^= state << 8;
        let key = vec![i, (state >> 24) as u8];
        let value = vec![(state >> 32) as u8; 100 + (state as usize % 450)];
        model.insert(key.clone(), value.clone());
        operations.push(Mutation::Put(key, value));
    }
    assert_eq!(store.batch(&operations).unwrap(), model.len());
    drop(store);
    let mut store = PersistentBTree::open(&pages, &manifest).unwrap();
    let expected: Vec<_> = model.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    assert_eq!(store.entries().unwrap(), expected);
    assert_eq!(store.range(Some(&[5]), Some(&[23])).unwrap(),
        expected.into_iter().filter(|(k,_)| k.as_slice() >= &[5u8][..]
            && k.as_slice() <= &[23u8][..]).collect::<Vec<_>>());
    drop(store);
    fs::remove_dir_all(&home).unwrap();
}
