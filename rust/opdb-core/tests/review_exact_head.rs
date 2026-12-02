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


#[test]
fn independent_mixed_bytes_reopen_and_immutable_prefix() {
    let n=RUN.fetch_add(1,Ordering::Relaxed);
    let home=std::env::temp_dir().join(format!("opdb-review-mix-244-{}-{n}",std::process::id()));
    fs::create_dir(&home).unwrap();
    let pages=home.join("pages");
    let manifest=home.join("manifest");
    let mut store=PersistentBTree::create(&pages,&manifest).unwrap();
    let sizes=[500,1400,0,600,1100,300,1900,40,1500,100,800,600];
    let mut expected=BTreeMap::new();
    let mut ops=Vec::new();
    for (i,size) in sizes.into_iter().enumerate() {
        let k=vec![i as u8, 0xFF, 0];
        let value=vec![(i as u8).wrapping_mul(13);size];
        expected.insert(k.clone(),value.clone());
        ops.push(Mutation::Put(k,value));
    }
    let before=fs::read(&pages).unwrap();
    assert_eq!(store.batch(&ops).unwrap(),expected.len());
    let after=fs::read(&pages).unwrap();
    assert!(after.starts_with(&before),"COW must never rewrite published bytes");
    drop(store);
    let mut reopened=PersistentBTree::open(&pages,&manifest).unwrap();
    let actual:BTreeMap<Vec<u8>,Vec<u8>>=reopened.entries().unwrap().into_iter().collect();
    assert_eq!(actual,expected);
    drop(reopened);
    fs::remove_dir_all(&home).unwrap();
}


#[test]
fn twelve_huge_values_unrepresentable_tree_fails_without_writes() {
    // Every page can contain only one 3000-byte record. With all leaves
    // at equal depth, the only node counts are 1,3,7,15,..., not 12.
    let n=RUN.fetch_add(1,Ordering::Relaxed);
    let home=std::env::temp_dir().join(format!("opdb-review-no-fit-244-{}-{n}",std::process::id()));
    fs::create_dir(&home).unwrap();
    let pages=home.join("pages");
    let manifest=home.join("manifest");
    let mut store=PersistentBTree::create(&pages,&manifest).unwrap();
    let prior=fs::read(&pages).unwrap();
    let root=fs::read(&manifest).unwrap();
    let batch:Vec<Mutation>=(0..12u8)
        .map(|i| Mutation::Put(vec![i],vec![i;3000])).collect();
    let outcome=store.batch(&batch);
    assert!(matches!(outcome,
        Err(opdb_core::btree_persistent::PersistentError::RecordTooLarge)),
        "unrepresentable v0 layout must fail before publication");
    assert_eq!(fs::read(&pages).unwrap(),prior);
    assert_eq!(fs::read(&manifest).unwrap(),root);
    store.put(vec![99],vec![9]).unwrap();
    drop(store);
    assert_eq!(PersistentBTree::open(&pages,&manifest).unwrap()
        .get(&[99]).unwrap(),Some(vec![9]));
    fs::remove_dir_all(&home).unwrap();
}
