#![cfg(unix)]
// Independent TASK-087 feasibility probe: twenty durable, same-key and
// different-key replacements retain exact model results after restart.
use opdb_core::btree_persistent::{Mutation, PersistentBTree};
use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);

#[test]
fn existing_key_replacements_reopen_and_match_independent_model() {
    let n=NEXT.fetch_add(1,Ordering::Relaxed);
    let home=std::env::temp_dir().join(format!(
        "opdb-task087-probe-{}-{n}",std::process::id()));
    fs::create_dir(&home).unwrap();
    let pages=home.join("pages");
    let manifest=home.join("root");
    let mut store=PersistentBTree::create(&pages,&manifest).unwrap();
    let mut model:BTreeMap<Vec<u8>,Vec<u8>>=(0..60u16)
        .map(|i|(i.to_be_bytes().to_vec(),vec![i as u8;32])).collect();
    let batch:Vec<_>=model.iter()
        .map(|(k,v)| Mutation::Put(k.clone(),v.clone())).collect();
    store.batch(&batch).unwrap();
    for i in 0..20u8 {
        let key=((i as u16*23)%60).to_be_bytes().to_vec();
        let value=vec![i^0xC3; 32];
        let old=model.insert(key.clone(),value.clone());
        assert_eq!(store.put(key,value).unwrap(),old);
    }
    drop(store);
    let mut reopened=PersistentBTree::open(&pages,&manifest).unwrap();
    assert_eq!(reopened.generation(),22);
    let actual=reopened.entries().unwrap();
    let expected:Vec<_>=model.iter().map(|(k,v)|(k.clone(),v.clone())).collect();
    assert_eq!(actual,expected);
    drop(reopened);
    fs::remove_dir_all(&home).unwrap();
    println!("TASK_087_REPLACEMENT_MODEL_PASS");
}
