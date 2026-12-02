#![cfg(unix)]
// Independent TASK-085 test: different seed and batch structure. The oracle
// applies every operation in its original input order.
use opdb_core::btree_persistent::{Mutation, PersistentBTree};
use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);

#[test]
fn independent_last_write_wins_and_cow_prefix_reopen() {
    let n=NEXT.fetch_add(1,Ordering::Relaxed);
    let home=std::env::temp_dir().join(format!(
        "opdb-review-246-{}-{n}",std::process::id()
    ));
    fs::create_dir(&home).unwrap();
    let pages=home.join("pages");
    let manifest=home.join("root");
    let mut store=PersistentBTree::create(&pages,&manifest).unwrap();
    let mut oracle=BTreeMap::<Vec<u8>,Vec<u8>>::new();
    let mut state=0x9E37_79B9_7F4A_7C15u64;
    for batch_id in 0..4u8 {
        let before=fs::read(&pages).unwrap();
        let mut batch=Vec::new();
        for pos in 0..175u16 {
            state^=state<<13;
            state^=state>>7;
            state^=state<<17;
            let number=((state >> 8) % 70) as u8;
            let key=if number%13==0 {Vec::new()} else {vec![0xFF,number,0]};
            let mutation=if (pos as u64 + state)%7<2 {
                oracle.remove(&key);
                Mutation::Delete(key)
            } else {
                let value=if pos%8==0 {Vec::new()} else {vec![batch_id,pos as u8,number]};
                oracle.insert(key.clone(),value.clone());
                Mutation::Put(key,value)
            };
            batch.push(mutation);
        }
        let count=store.batch(&batch).unwrap();
        assert_eq!(count,oracle.len(),"batch {batch_id}");
        assert!(fs::read(&pages).unwrap().starts_with(&before));
        drop(store);
        store=PersistentBTree::open(&pages,&manifest).unwrap();
        let expected:Vec<_>=oracle.iter().map(|(k,v)|(k.clone(),v.clone())).collect();
        assert_eq!(store.entries().unwrap(),expected);
        assert_eq!(store.range(None,None).unwrap(),expected);
        for (k,v) in &oracle {assert_eq!(store.get(k).unwrap(),Some(v.clone()));}
    }
    drop(store);
    fs::remove_dir_all(&home).unwrap();
}
