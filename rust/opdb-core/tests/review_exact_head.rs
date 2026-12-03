#![cfg(unix)]
// Independent baseline proof for TASK-086: current single-key replacement
// rebuilds many immutable pages; a future fast path has something to improve.
use opdb_core::btree_persistent::{Mutation, PersistentBTree};
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);

#[test]
fn existing_single_key_replacement_currently_appends_multiple_pages() {
    let n=NEXT.fetch_add(1, Ordering::Relaxed);
    let home=std::env::temp_dir().join(format!(
        "opdb-task086-baseline-{}-{n}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let pages=home.join("pages");
    let manifest=home.join("root");
    let mut store=PersistentBTree::create(&pages,&manifest).unwrap();
    let batch:Vec<_>=(0..180u16)
        .map(|i| Mutation::Put(i.to_be_bytes().to_vec(),vec![i as u8;32]))
        .collect();
    store.batch(&batch).unwrap();
    let old_len=fs::metadata(&pages).unwrap().len();
    let key=77u16.to_be_bytes().to_vec();
    assert_eq!(store.put(key.clone(),vec![0xBC;32]).unwrap(),Some(vec![77u8;32]));
    let new_len=fs::metadata(&pages).unwrap().len();
    let appended=(new_len-old_len)/4096;
    assert!(appended>=8,
        "baseline expected full-tree COW page rebuild, got only {appended} pages");
    drop(store);
    let mut reopened=PersistentBTree::open(&pages,&manifest).unwrap();
    assert_eq!(reopened.get(&key).unwrap(),Some(vec![0xBC;32]));
    drop(reopened);
    fs::remove_dir_all(&home).unwrap();
    println!("TASK_086_CURRENT_BASELINE_APPENDED_PAGES={appended}");
}
