#![cfg(unix)]
// Independent TASK-084 reviewer probe: inspect actual root separators and
// compare inclusive bounded queries with a separately built BTreeMap.
use opdb_core::btree_manifest::RootPublisher;
use opdb_core::btree_persistent::{Mutation, PersistentBTree};
use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
static N: AtomicU64 = AtomicU64::new(0);

#[test]
fn independent_separator_equality_and_absent_byte_bounds() {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let home=std::env::temp_dir().join(format!(
        "opdb-review-245-{}-{n}",std::process::id()
    ));
    fs::create_dir(&home).unwrap();
    let pages=home.join("pages");
    let manifest=home.join("manifest");
    let mut oracle=BTreeMap::new();
    for i in 0..140u16 {
        let key=vec![0xA7,(i >> 8) as u8,i as u8];
        let value=vec![(i as u8).wrapping_mul(37); i as usize % 19];
        oracle.insert(key,value);
    }
    oracle.insert(vec![],vec![0xFA]);
    oracle.insert(vec![0xFF],vec![]);
    let mut writer=PersistentBTree::create(&pages,&manifest).unwrap();
    let batch:Vec<_>=oracle.iter()
        .map(|(k,v)| Mutation::Put(k.clone(),v.clone())).collect();
    writer.batch(&batch).unwrap();
    drop(writer);

    // Independent read of the actual published root separators.
    let mut publisher=RootPublisher::open(&pages,&manifest).unwrap();
    let root_id=publisher.root().unwrap().root_id;
    let root=publisher.read_page(root_id).unwrap();
    assert!(!root.children.is_empty(),"review must exercise internal boundaries");
    let separators:Vec<_>=root.entries.iter().map(|(k,_)| k.clone()).collect();
    drop(publisher);

    let mut db=PersistentBTree::open(&pages,&manifest).unwrap();
    let (everything,all_visits)=db.range_with_page_count(None,None).unwrap();
    assert_eq!(everything,
        oracle.iter().map(|(k,v)|(k.clone(),v.clone())).collect::<Vec<_>>());
    let mut cases:Vec<(Option<Vec<u8>>, Option<Vec<u8>>)>=vec![
        (None,Some(vec![])), (Some(vec![0xFF]),None),
        (Some(vec![0xA7,0,0xF0]),Some(vec![0xA7,0,0xF1])),
        (Some(vec![0xFF,0]),None),
        (Some(vec![0xFE]),Some(vec![0x00])),
    ];
    for sep in &separators {
        cases.push((Some(sep.clone()),Some(sep.clone())));
        cases.push((None,Some(sep.clone())));
        cases.push((Some(sep.clone()),None));
    }
    let mut savings=0;
    for (lo,hi) in cases {
        let expected:Vec<_>=oracle.iter().filter(|(k,_)| {
            lo.as_deref().is_none_or(|a| k.as_slice()>=a)
                && hi.as_deref().is_none_or(|b| k.as_slice()<=b)
        }).map(|(k,v)|(k.clone(),v.clone())).collect();
        let (actual,visited)=db.range_with_page_count(lo.as_deref(),hi.as_deref()).unwrap();
        assert_eq!(actual,expected,"separator bounds {lo:?}..{hi:?}");
        assert!(visited<=all_visits);
        if visited<all_visits {savings+=1; }
    }
    assert!(savings>0,"pruning must skip at least one subtree");
    drop(db);
    fs::remove_dir_all(&home).unwrap();
}
