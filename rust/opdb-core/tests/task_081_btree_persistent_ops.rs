#![cfg(unix)]
use opdb_core::btree_persistent::{Mutation, PersistentBTree, PersistentError};
use opdb_core::btree_manifest::{CommitBoundary, ManifestError, RootPublisher};
use opdb_core::btree_disk::DiskPage;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

static SEQ: AtomicU64 = AtomicU64::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "opdb-task081-{}-{n}", std::process::id()
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn pages(&self) -> PathBuf { self.0.join("pages") }
    fn root(&self) -> PathBuf { self.0.join("root") }
}
impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn check(db: &mut PersistentBTree, model: &BTreeMap<Vec<u8>, Vec<u8>>) {
    let expected: Vec<_> = model.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    assert_eq!(db.entries().unwrap(), expected);
    for (k, v) in model {
        assert_eq!(db.get(k).unwrap(), Some(v.clone()));
    }
    for (lo, hi) in [
        (None, None), (Some(vec![]), None),
        (Some(vec![0]), Some(vec![127])),
        (Some(vec![255]), Some(vec![255])),
        (Some(vec![255]), Some(vec![0])),
    ] {
        let expected: Vec<_> = model.iter()
            .filter(|(k, _)| {
                lo.as_ref().is_none_or(|x| *k >= x)
                    && hi.as_ref().is_none_or(|x| *k <= x)
            })
            .map(|(k, v)| (k.clone(), v.clone())).collect();
        assert_eq!(db.range(lo.as_deref(), hi.as_deref()).unwrap(), expected);
    }
}

#[test]
fn eighty_batch_trace_with_reopen_after_every_commit() {
    let f = Fixture::new();
    let mut db = PersistentBTree::create(f.pages(), f.root()).unwrap();
    let mut model = BTreeMap::new();
    let mut seed = 0xBC52_A301_B8D7_1979u64;
    for i in 0..80u8 {
        seed ^= seed << 7;
        seed ^= seed >> 9;
        seed ^= seed << 8;
        let key = if i % 13 == 0 { vec![] } else {
            vec![(seed % 31) as u8, (seed >> 17) as u8]
        };
        let value = if i % 11 == 0 { vec![] } else { vec![i, 0, (seed >> 32) as u8] };
        let mut batch = vec![Mutation::Put(key.clone(), value.clone())];
        model.insert(key, value);
        if i % 5 == 0 {
            let removed = vec![(seed >> 10) as u8, (seed >> 20) as u8];
            batch.push(Mutation::Delete(removed.clone()));
            model.remove(&removed);
        }
        let count = db.batch(&batch).unwrap();
        assert_eq!(count, model.len());
        drop(db);
        db = PersistentBTree::open(f.pages(), f.root()).unwrap();
        assert_eq!(db.generation(), u64::from(i) + 2);
        check(&mut db, &model);
    }
}

#[test]
fn split_delete_merge_reopen_and_immutable_old_pages() {
    let f = Fixture::new();
    let mut db = PersistentBTree::create(f.pages(), f.root()).unwrap();
    let mut model = BTreeMap::new();
    let ops: Vec<_> = (0..96u8).rev().map(|i| {
        model.insert(vec![i], vec![i, i ^ 0xAA]);
        Mutation::Put(vec![i], vec![i, i ^ 0xAA])
    }).collect();
    db.batch(&ops).unwrap();
    let first_bytes = fs::metadata(f.pages()).unwrap().len();
    check(&mut db, &model);
    let mut remove = Vec::new();
    for i in 0..90u8 {
        remove.push(Mutation::Delete(vec![i]));
        model.remove(&vec![i]);
    }
    db.batch(&remove).unwrap();
    assert!(fs::metadata(f.pages()).unwrap().len() > first_bytes);
    drop(db);
    let mut db = PersistentBTree::open(f.pages(), f.root()).unwrap();
    check(&mut db, &model);
    for i in 90..96u8 {
        assert_eq!(db.delete(&[i]).unwrap(), Some(vec![i, i ^ 0xAA]));
    }
    assert!(db.entries().unwrap().is_empty());
    drop(db);
    assert!(PersistentBTree::open(f.pages(), f.root()).unwrap().entries().unwrap().is_empty());
}

#[test]
fn batch_rollback_on_ambiguous_fault_poison_and_reopen() {
    let f = Fixture::new();
    let mut db = PersistentBTree::create(f.pages(), f.root()).unwrap();
    db.batch(&[
        Mutation::Put(vec![1], vec![10]),
        Mutation::Put(vec![2], vec![20]),
    ]).unwrap();
    let generation = db.generation();
    let outcome = db.batch_with_hook(&[
        Mutation::Delete(vec![1]),
        Mutation::Put(vec![2], vec![99]),
    ], |step| {
        if step == CommitBoundary::TempSynced {
            Err(io::Error::other("injected crash before rename"))
        } else { Ok(()) }
    });
    assert!(outcome.is_err());
    assert!(matches!(db.get(&[2]), Err(PersistentError::Poisoned)));
    assert!(matches!(db.put(vec![3], vec![3]), Err(PersistentError::Poisoned)));
    drop(db);
    let mut reopened = PersistentBTree::open(f.pages(), f.root()).unwrap();
    assert_eq!(reopened.generation(), generation);
    assert_eq!(reopened.get(&[1]).unwrap(), Some(vec![10]));
    assert_eq!(reopened.get(&[2]).unwrap(), Some(vec![20]));
}

#[test]
fn rejected_oversized_value_leaves_committed_root_unchanged() {
    let f = Fixture::new();
    let mut db = PersistentBTree::create(f.pages(), f.root()).unwrap();
    let generation = db.generation();
    assert!(matches!(
        db.put(vec![3], vec![0xED; 6000]),
        Err(PersistentError::RecordTooLarge)
    ));
    assert_eq!(db.generation(), generation);
    db.put(vec![3], vec![7]).unwrap();
    drop(db);
    let mut db = PersistentBTree::open(f.pages(), f.root()).unwrap();
    assert_eq!(db.get(&[3]).unwrap(), Some(vec![7]));
}

#[test]
fn second_writer_is_rejected_without_writing() {
    let f = Fixture::new();
    let db = PersistentBTree::create(f.pages(), f.root()).unwrap();
    assert!(PersistentBTree::open(f.pages(), f.root()).is_err());
    drop(db);
    assert!(PersistentBTree::open(f.pages(), f.root()).is_ok());
}

#[test]
fn external_page_corruption_poison_reader_before_next_write() {
    let f = Fixture::new();
    let mut db = PersistentBTree::create(f.pages(), f.root()).unwrap();
    db.put(vec![1], vec![2]).unwrap();
    // Latest root sits at the final page. Corrupt CRC-protected payload.
    let mut file = fs::OpenOptions::new().write(true).open(f.pages()).unwrap();
    let last = fs::metadata(f.pages()).unwrap().len() - 4096;
    file.seek(SeekFrom::Start(last + 40)).unwrap();
    file.write_all(&[0xAA]).unwrap();
    file.sync_all().unwrap();
    drop(file);
    assert!(db.get(&[1]).is_err());
    assert!(matches!(db.put(vec![2], vec![3]), Err(PersistentError::Poisoned)));
}

#[test]
fn killed_writer_child() {
    let home = match std::env::var_os("OPDB_TASK081_CHILD") {
        Some(dir) => PathBuf::from(dir), None => return,
    };
    let mut db = PersistentBTree::open(home.join("pages"), home.join("root")).unwrap();
    db.batch_with_hook(&[
        Mutation::Delete(vec![1]), Mutation::Put(vec![2], vec![88])
    ], |step| {
        if step == CommitBoundary::TempSynced {
            fs::write(home.join("ready"), b"ready").unwrap();
            loop { thread::park_timeout(Duration::from_secs(30)); }
        }
        Ok(())
    }).unwrap();
}

#[test]
fn subprocess_sigkill_during_batch_keeps_previously_acknowledged_values() {
    let f = Fixture::new();
    let mut db = PersistentBTree::create(f.pages(), f.root()).unwrap();
    db.put(vec![1], vec![11]).unwrap();
    drop(db);
    let mut child = Command::new(std::env::current_exe().unwrap())
        .arg("--exact").arg("killed_writer_child").arg("--nocapture")
        .env("OPDB_TASK081_CHILD", &f.0)
        .stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    let start = Instant::now();
    while !f.0.join("ready").exists() && start.elapsed() < Duration::from_secs(10) {
        assert!(child.try_wait().unwrap().is_none(), "writer exited before boundary");
        thread::sleep(Duration::from_millis(10));
    }
    assert!(f.0.join("ready").exists(), "no commit boundary reached");
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());
    let mut db = PersistentBTree::open(f.pages(), f.root()).unwrap();
    assert_eq!(db.get(&[1]).unwrap(), Some(vec![11]));
    assert_eq!(db.get(&[2]).unwrap(), None);
}


#[test]
fn reopen_rejects_tree_with_unequal_leaf_depths() {
    let f = Fixture::new();
    let mut store = RootPublisher::create(f.pages(), f.root()).unwrap();
    let left = store.allocate_page_id().unwrap();
    let inner_left = store.allocate_page_id().unwrap();
    let inner_right = store.allocate_page_id().unwrap();
    let internal = store.allocate_page_id().unwrap();
    let root = store.allocate_page_id().unwrap();
    let leaf = |id, key: &[u8]| DiskPage {
        id, generation: 1,
        entries: vec![(key.to_vec(), vec![1])],
        children: vec![],
    };
    let inner = DiskPage {
        id: internal, generation: 1,
        entries: vec![(b"t".to_vec(), vec![1])],
        children: vec![inner_left, inner_right],
    };
    let top = DiskPage {
        id: root, generation: 1,
        entries: vec![(b"m".to_vec(), vec![1])],
        children: vec![left, internal],
    };
    store.publish(&[
        leaf(left, b"a"), leaf(inner_left, b"s"), leaf(inner_right, b"z"),
        inner, top,
    ], root).unwrap();
    drop(store);
    assert!(matches!(
        RootPublisher::open(f.pages(), f.root()),
        Err(ManifestError::InvalidGraph { .. })
    ));
}
