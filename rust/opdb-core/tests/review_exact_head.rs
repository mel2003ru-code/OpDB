#![cfg(unix)]
// Independent exact-head probe: different seed, mixed operation order,
// byte bounds and an uncertain post-rename commit. Not in task PR.
use opdb_core::btree_persistent::{Mutation, PersistentBTree};
use opdb_core::btree_manifest::CommitBoundary;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
static N: AtomicU64 = AtomicU64::new(0);

#[test]
fn independent_mixed_trace_and_postrename_fail_closed() {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let home = std::env::temp_dir().join(format!(
        "opdb-review-242-{}-{n}", std::process::id()
    ));
    fs::create_dir(&home).unwrap();
    let pages = home.join("pages");
    let manifest = home.join("root");
    let mut db = PersistentBTree::create(&pages, &manifest).unwrap();
    let mut oracle = BTreeMap::<Vec<u8>, Vec<u8>>::new();
    let mut seed = 0x8791_D4CE_09B1_3287u64;
    for i in 0..55u8 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let key = vec![(seed >> 8) as u8, (seed >> 24) as u8, i % 4];
        if i % 6 == 0 {
            let removed = oracle.remove(&key);
            assert_eq!(db.delete(&key).unwrap(), removed);
        } else {
            let value = vec![i, (seed >> 40) as u8];
            let replaced = oracle.insert(key.clone(), value.clone());
            assert_eq!(db.put(key, value).unwrap(), replaced);
        }
        if i % 4 == 0 {
            drop(db);
            db = PersistentBTree::open(&pages, &manifest).unwrap();
        }
        let actual: BTreeMap<_, _> = db.entries().unwrap().into_iter().collect();
        assert_eq!(actual, oracle, "after operation {i}");
        let lower = vec![0x40];
        let upper = vec![0xC0];
        let expected: Vec<_> = oracle.range(lower.clone()..=upper.clone())
            .map(|(k, v)| (k.clone(), v.clone())).collect();
        assert_eq!(db.range(Some(&lower), Some(&upper)).unwrap(), expected);
    }
    let old = oracle.clone();
    let uncertain = db.batch_with_hook(&[
        Mutation::Delete(vec![0]),
        Mutation::Put(vec![255, 0, 0], vec![7]),
    ], |stage| {
        if stage == CommitBoundary::Renamed {
            Err(io::Error::other("independent ambiguous post-rename fault"))
        } else { Ok(()) }
    });
    assert!(uncertain.is_err());
    drop(db);
    let mut reopened = PersistentBTree::open(&pages, &manifest).unwrap();
    // Rename may have made the new root visible before an acknowledged write.
    let actual: BTreeMap<_, _> = reopened.entries().unwrap().into_iter().collect();
    let mut changed = old.clone();
    changed.remove(&vec![0]);
    changed.insert(vec![255, 0, 0], vec![7]);
    assert!(actual == old || actual == changed);
    fs::remove_dir_all(&home).unwrap();
}
