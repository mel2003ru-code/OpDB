#![cfg(unix)]
// Independent reviewer regression: heterogeneous entry lengths must be
// partitioned by *bytes*, not by equal record counts.
use opdb_core::btree_persistent::{Mutation, PersistentBTree};
use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
static RUN: AtomicU64 = AtomicU64::new(0);

#[test]
fn unequal_3000_1900_empty_40_lengths_have_a_valid_balanced_layout() {
    let n=RUN.fetch_add(1,Ordering::Relaxed);
    let home=std::env::temp_dir().join(format!("opdb-review-244-{}-{n}",std::process::id()));
    fs::create_dir(&home).unwrap();
    let pages=home.join("pages");
    let manifest=home.join("manifest");
    let mut store=PersistentBTree::create(&pages,&manifest).unwrap();
    let model: BTreeMap<Vec<u8>,Vec<u8>> = [
        (vec![1],vec![1;3000]), (vec![2],vec![2;1900]),
        (vec![3],vec![]), (vec![4],vec![4;40]),
    ].into_iter().collect();
    let batch: Vec<_> = model.iter().map(|(k,v)| Mutation::Put(k.clone(),v.clone())).collect();
    // Valid B-tree: left leaf holds 3000-byte record, root separator holds
    // 1900-byte record, right leaf holds 0/40-byte records. All three pages
    // encode below the v0 4096-byte limit and both leaves are at depth 1.
    assert_eq!(store.batch(&batch).unwrap(),4,"equal-count-only partition is invalid");
    drop(store);
    let mut opened=PersistentBTree::open(&pages,&manifest).unwrap();
    let actual: BTreeMap<Vec<u8>,Vec<u8>> = opened.entries().unwrap().into_iter().collect();
    assert_eq!(actual,model);
    drop(opened);
    fs::remove_dir_all(&home).unwrap();
}
