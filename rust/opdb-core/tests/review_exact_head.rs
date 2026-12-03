#![cfg(unix)]
// Independent TASK-086 second-seed probe, not included in the proposed PR:
// binary key ordering, varying value widths, repeated no-split replacements,
// file prefix immutability and recovery after multiple acknowledgments.
use opdb_core::btree_persistent::{Mutation, PersistentBTree};
use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);

#[test]
fn independent_140_binary_records_and_30_path_only_replacements() {
    let n=NEXT.fetch_add(1,Ordering::Relaxed);
    let home=std::env::temp_dir().join(format!(
        "opdb-review-249-{}-{n}",std::process::id()));
    fs::create_dir(&home).unwrap();
    let pages=home.join("pages");
    let manifest=home.join("root");
    let mut oracle=BTreeMap::new();
    oracle.insert(Vec::new(),vec![0]);
    oracle.insert(vec![0xFF],vec![]);
    for index in 0..140u16 {
        oracle.insert(vec![0x81,(index>>8) as u8,index as u8],
                      vec![(index as u8).wrapping_mul(31); 14+(index as usize % 15)]);
    }
    let mut store=PersistentBTree::create(&pages,&manifest).unwrap();
    let mut batch:Vec<_>=oracle.iter()
        .map(|(k,v)| Mutation::Put(k.clone(),v.clone())).collect();
    batch.reverse(); // different insertion order and byte-value widths
    store.batch(&batch).unwrap();
    let mut state=0x9E3779B97F4A7C15u64;
    let mut saved=fs::read(&pages).unwrap();
    for round in 0..30u8 {
        state=state.wrapping_mul(6364136223846793005).wrapping_add(1);
        let index=((state>>32) % 140) as u16;
        let key=vec![0x81,(index>>8) as u8,index as u8];
        let value=vec![round^0xA7; 5+((round as usize*7)%41)];
        let old=oracle.insert(key.clone(),value.clone());
        assert_eq!(store.put(key,value).unwrap(),old);
        let actual=fs::read(&pages).unwrap();
        assert!(actual.starts_with(&saved),"published bytes changed at round {round}");
        let delta=(actual.len()-saved.len())/4096;
        assert!(delta>=1 && delta<=3,
            "no-split existing-key update appended {delta} pages, expected <=3");
        saved=actual;
        if round%6==5 {
            drop(store);
            store=PersistentBTree::open(&pages,&manifest).unwrap();
            let expected:Vec<_>=oracle.iter().map(|(k,v)|(k.clone(),v.clone())).collect();
            assert_eq!(store.entries().unwrap(),expected);
            for (k,v) in &oracle {assert_eq!(store.get(k).unwrap(),Some(v.clone()));}
        }
    }
    drop(store);
    fs::remove_dir_all(&home).unwrap();
    println!("TASK_086_REVIEW_APPENDED_PAGES_MAX=3");
}
