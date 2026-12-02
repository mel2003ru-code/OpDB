#![cfg(unix)]
// TASK-085: independently apply each mutation in original order to a
// standard BTreeMap, not to the storage implementation under test.
use opdb_core::btree_persistent::{Mutation, PersistentBTree, PersistentError};
use opdb_core::btree_manifest::CommitBoundary;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture(std::path::PathBuf);
impl Fixture {
    fn new() -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "opdb-task085-{}-{n}", std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn pages(&self) -> std::path::PathBuf { self.0.join("pages") }
    fn root(&self) -> std::path::PathBuf { self.0.join("root") }
}
impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn apply(oracle: &mut BTreeMap<Vec<u8>, Vec<u8>>, mutations: &[Mutation]) {
    for mutation in mutations {
        match mutation {
            Mutation::Put(key, value) => { oracle.insert(key.clone(), value.clone()); }
            Mutation::Delete(key) => { oracle.remove(key); }
        }
    }
}

fn check(db: &mut PersistentBTree, oracle: &BTreeMap<Vec<u8>, Vec<u8>>) {
    let expected: Vec<_> = oracle.iter()
        .map(|(key, value)| (key.clone(), value.clone())).collect();
    assert_eq!(db.entries().unwrap(), expected);
    assert_eq!(db.range(None, None).unwrap(), expected);
    for (key, value) in oracle {
        assert_eq!(db.get(key).unwrap(), Some(value.clone()));
    }
}

#[test]
fn last_operation_wins_for_repeated_binary_keys_and_delete_put_chains() {
    let f = Fixture::new();
    let mut db = PersistentBTree::create(f.pages(), f.root()).unwrap();
    let key = vec![0, 0xFF, 0];
    let ops = vec![
        Mutation::Put(key.clone(), vec![1]),
        Mutation::Put(Vec::new(), vec![]),
        Mutation::Delete(key.clone()),
        Mutation::Put(vec![255], vec![8]),
        Mutation::Put(key.clone(), vec![2]),
        Mutation::Delete(vec![255]),
        Mutation::Put(key.clone(), vec![3]),
        Mutation::Delete(vec![99]),
        Mutation::Put(vec![255], vec![]),
        Mutation::Put(Vec::new(), vec![0, 1]),
    ];
    let mut oracle = BTreeMap::new();
    apply(&mut oracle, &ops);
    assert_eq!(db.batch(&ops).unwrap(), oracle.len());
    check(&mut db, &oracle);
    drop(db);
    let mut db = PersistentBTree::open(f.pages(), f.root()).unwrap();
    check(&mut db, &oracle);
    assert_eq!(db.get(&key).unwrap(), Some(vec![3]));
    assert_eq!(db.get(&[]).unwrap(), Some(vec![0, 1]));
    assert_eq!(db.get(&[255]).unwrap(), Some(vec![]));
}

#[test]
fn shuffled_1500_mutations_reopen_per_batch_vs_independent_oracle() {
    let f = Fixture::new();
    let mut db = PersistentBTree::create(f.pages(), f.root()).unwrap();
    let mut oracle = BTreeMap::new();
    let mut seed = 0xA58C_913E_B0D2_41F9u64;
    let mut generation = db.generation();
    for batch_idx in 0..15usize {
        let mut batch = Vec::new();
        for serial in 0..100u32 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let number = ((seed >> 32) % 100) as u8;
            let key = if number % 19 == 0 {
                Vec::new()
            } else {
                vec![0xA7, number, (number.wrapping_mul(29)) ^ 0xFF]
            };
            let op = if (seed ^ u64::from(serial)) % 5 == 0 {
                Mutation::Delete(key)
            } else {
                Mutation::Put(key, if serial % 9 == 0 { Vec::new() } else {
                    vec![number, (batch_idx & 255) as u8, serial as u8, 0]
                })
            };
            batch.push(op);
        }
        apply(&mut oracle, &batch);
        assert_eq!(db.batch(&batch).unwrap(), oracle.len());
        generation += 1;
        assert_eq!(db.generation(), generation);
        drop(db);
        db = PersistentBTree::open(f.pages(), f.root()).unwrap();
        check(&mut db, &oracle);
    }
}

#[test]
fn rejected_oversized_update_does_not_partial_merge_or_touch_disk() {
    let f = Fixture::new();
    let mut db = PersistentBTree::create(f.pages(), f.root()).unwrap();
    db.batch(&[Mutation::Put(vec![1], vec![10])]).unwrap();
    let initial_pages = fs::read(f.pages()).unwrap();
    let initial_manifest = fs::read(f.root()).unwrap();
    let generation = db.generation();
    let ops = vec![
        Mutation::Delete(vec![1]),
        Mutation::Put(vec![2], vec![20]),
        Mutation::Put(vec![2], vec![3; 6000]),
        Mutation::Put(vec![3], vec![30]),
    ];
    assert!(matches!(db.batch(&ops), Err(PersistentError::RecordTooLarge)));
    assert_eq!(db.generation(), generation);
    assert_eq!(fs::read(f.pages()).unwrap(), initial_pages);
    assert_eq!(fs::read(f.root()).unwrap(), initial_manifest);
    assert_eq!(db.get(&[1]).unwrap(), Some(vec![10]));
    assert_eq!(db.get(&[2]).unwrap(), None);
}

#[test]
fn repeated_mutations_poison_on_uncertain_fsync_and_reopen_previous_root() {
    let f = Fixture::new();
    let mut db = PersistentBTree::create(f.pages(), f.root()).unwrap();
    db.put(vec![7], vec![7]).unwrap();
    let old_generation = db.generation();
    let result = db.batch_with_hook(&[
        Mutation::Put(vec![7], vec![8]),
        Mutation::Delete(vec![7]),
        Mutation::Put(vec![7], vec![9]),
    ], |stage| {
        if stage == CommitBoundary::TempSynced {
            Err(io::Error::other("injected non-acknowledged failure"))
        } else { Ok(()) }
    });
    assert!(result.is_err());
    assert!(matches!(db.get(&[7]), Err(PersistentError::Poisoned)));
    drop(db);
    let mut reopened = PersistentBTree::open(f.pages(), f.root()).unwrap();
    assert_eq!(reopened.generation(), old_generation);
    assert_eq!(reopened.get(&[7]).unwrap(), Some(vec![7]));
}
