#![cfg(unix)]
// TASK-083: size-aware immutable B-tree page planning, independently checked
// against the standard-library BTreeMap after commits and fresh-file reopen.
use opdb_core::btree_persistent::{Mutation, PersistentBTree, PersistentError};
use opdb_core::btree_manifest::CommitBoundary;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static N: AtomicU64 = AtomicU64::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let n = N.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "opdb-task083-{}-{n}", std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn pages(&self) -> PathBuf { self.0.join("pages") }
    fn manifest(&self) -> PathBuf { self.0.join("root") }
}
impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn verify(db: &mut PersistentBTree, model: &BTreeMap<Vec<u8>, Vec<u8>>) {
    let ordered: Vec<_> = model.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    assert_eq!(db.entries().unwrap(), ordered);
    for (k, v) in model {
        assert_eq!(db.get(k).unwrap(), Some(v.clone()));
    }
    assert_eq!(db.range(None, None).unwrap(), ordered);
    assert_eq!(db.range(Some(&[1]), Some(&[5])).unwrap(),
        ordered.iter().filter(|(k, _)| k.as_slice() >= &[1u8][..] && k.as_slice() <= &[5u8][..])
            .cloned().collect::<Vec<_>>());
}

#[test]
fn eight_medium_values_fit_by_adding_a_parent_page() {
    let f = Fixture::new();
    let mut db = PersistentBTree::create(f.pages(), f.manifest()).unwrap();
    let mut oracle = BTreeMap::new();
    let mut ops = Vec::new();
    for i in 0..8u8 {
        let key = vec![i];
        let value = vec![0xA5 ^ i; 600];
        oracle.insert(key.clone(), value.clone());
        ops.push(Mutation::Put(key, value));
    }
    // Eight individual records fit 4096 bytes; one combined leaf does not.
    assert_eq!(db.batch(&ops).unwrap(), 8);
    assert_eq!(db.generation(), 2);
    drop(db);
    let mut reopened = PersistentBTree::open(f.pages(), f.manifest()).unwrap();
    verify(&mut reopened, &oracle);
}

#[test]
fn seven_1900_byte_values_use_more_separators_without_corruption() {
    let f = Fixture::new();
    let mut db = PersistentBTree::create(f.pages(), f.manifest()).unwrap();
    let mut oracle = BTreeMap::new();
    let mut ops = Vec::new();
    for i in 0..7u8 {
        let key = vec![i];
        let value = vec![i; 1900];
        oracle.insert(key.clone(), value.clone());
        ops.push(Mutation::Put(key, value));
    }
    assert_eq!(db.batch(&ops).unwrap(), 7);
    drop(db);
    let mut reopened = PersistentBTree::open(f.pages(), f.manifest()).unwrap();
    verify(&mut reopened, &oracle);
    reopened.put(vec![2], vec![0xAB; 1500]).unwrap();
    oracle.insert(vec![2], vec![0xAB; 1500]);
    assert_eq!(reopened.delete(&[6]).unwrap(), Some(vec![6; 1900]));
    oracle.remove(&vec![6]);
    drop(reopened);
    let mut reopened = PersistentBTree::open(f.pages(), f.manifest()).unwrap();
    verify(&mut reopened, &oracle);
}

#[test]
fn seven_3000_byte_values_require_uniform_two_level_descendants() {
    let f = Fixture::new();
    let mut db = PersistentBTree::create(f.pages(), f.manifest()).unwrap();
    let mut oracle = BTreeMap::new();
    let mut ops = Vec::new();
    for i in 0..7u8 {
        let key = vec![i];
        let value = vec![i ^ 0x5C; 3000];
        oracle.insert(key.clone(), value.clone());
        ops.push(Mutation::Put(key, value));
    }
    assert_eq!(db.batch(&ops).unwrap(), oracle.len());
    drop(db);
    let mut reopened = PersistentBTree::open(f.pages(), f.manifest()).unwrap();
    verify(&mut reopened, &oracle);
}

#[test]
fn impossible_two_huge_records_do_not_touch_published_root() {
    let f = Fixture::new();
    let mut db = PersistentBTree::create(f.pages(), f.manifest()).unwrap();
    let previous_generation = db.generation();
    let previous_len = fs::metadata(f.pages()).unwrap().len();
    let previous_manifest = fs::read(f.manifest()).unwrap();
    let ops = vec![
        Mutation::Put(vec![1], vec![0x11; 3900]),
        Mutation::Put(vec![2], vec![0x22; 3900]),
    ];
    // Both records fit alone. A two-key, two-level tree cannot have
    // nonempty children under the current v0 B-tree degree invariant.
    assert!(matches!(db.batch(&ops), Err(PersistentError::RecordTooLarge)));
    assert_eq!(db.generation(), previous_generation);
    assert_eq!(fs::metadata(f.pages()).unwrap().len(), previous_len);
    assert_eq!(fs::read(f.manifest()).unwrap(), previous_manifest);
    db.put(vec![3], vec![42]).unwrap();
    drop(db);
    let mut reopened = PersistentBTree::open(f.pages(), f.manifest()).unwrap();
    assert_eq!(reopened.get(&[3]).unwrap(), Some(vec![42]));
}

#[test]
fn many_600_byte_values_survive_restart_and_batched_deletes() {
    let f = Fixture::new();
    let mut db = PersistentBTree::create(f.pages(), f.manifest()).unwrap();
    let mut oracle = BTreeMap::new();
    let mut ops = Vec::new();
    for i in 0..48u8 {
        let key = vec![i];
        let value = vec![i.wrapping_mul(3); 600];
        oracle.insert(key.clone(), value.clone());
        ops.push(Mutation::Put(key, value));
    }
    assert_eq!(db.batch(&ops).unwrap(), 48);
    drop(db);
    let mut db = PersistentBTree::open(f.pages(), f.manifest()).unwrap();
    verify(&mut db, &oracle);
    let mut deletes = Vec::new();
    for i in (0..48u8).step_by(3) {
        deletes.push(Mutation::Delete(vec![i]));
        oracle.remove(&vec![i]);
    }
    assert_eq!(db.batch(&deletes).unwrap(), oracle.len());
    drop(db);
    let mut db = PersistentBTree::open(f.pages(), f.manifest()).unwrap();
    verify(&mut db, &oracle);
}

#[test]
fn medium_record_batch_fails_closed_before_rename_and_reopens_prior_root() {
    let f = Fixture::new();
    let mut db = PersistentBTree::create(f.pages(), f.manifest()).unwrap();
    db.put(vec![1], vec![9]).unwrap();
    let generation = db.generation();
    let result = db.batch_with_hook(
        &(2..=9u8).map(|i| Mutation::Put(vec![i], vec![i; 600]))
            .collect::<Vec<_>>(),
        |boundary| {
            if boundary == CommitBoundary::TempSynced {
                Err(io::Error::other("independent fail-closed injection"))
            } else { Ok(()) }
        },
    );
    assert!(result.is_err());
    drop(db);
    let mut reopened = PersistentBTree::open(f.pages(), f.manifest()).unwrap();
    assert_eq!(reopened.generation(), generation);
    assert_eq!(reopened.get(&[1]).unwrap(), Some(vec![9]));
    for i in 2..=9u8 {
        assert_eq!(reopened.get(&[i]).unwrap(), None);
    }
}


#[test]
fn uneven_record_sizes_split_at_real_byte_boundaries() {
    // Regression from independent review: equal-count planning chooses
    // left [3000, 1900] and refuses the batch, whereas left [3000],
    // separator [1900], right [0, 40] is an ordinary balanced v0 tree.
    let f = Fixture::new();
    let mut store = PersistentBTree::create(f.pages(), f.manifest()).unwrap();
    let model: BTreeMap<Vec<u8>, Vec<u8>> = [
        (vec![1], vec![1; 3000]),
        (vec![2], vec![2; 1900]),
        (vec![3], Vec::new()),
        (vec![4], vec![4; 40]),
    ].into_iter().collect();
    let ops: Vec<_> = model.iter()
        .map(|(k, v)| Mutation::Put(k.clone(), v.clone())).collect();
    assert_eq!(store.batch(&ops).unwrap(), model.len());
    drop(store);
    let mut reopened = PersistentBTree::open(f.pages(), f.manifest()).unwrap();
    verify(&mut reopened, &model);
}
