#![cfg(unix)]
// TASK-086: independent std::collections::BTreeMap oracle, real disk page
// amplification, immutable old bytes, recovery and SIGKILL before rename.
use opdb_core::btree_manifest::{CommitBoundary, RootPublisher};
use opdb_core::btree_persistent::{Mutation, PersistentBTree, PersistentError};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static NEXT: AtomicU64 = AtomicU64::new(0);
const PAGE: u64 = 4096;

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "opdb-task086-{}-{n}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn pages(&self) -> PathBuf { self.0.join("pages") }
    fn root(&self) -> PathBuf { self.0.join("root") }
}
impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn model_180() -> BTreeMap<Vec<u8>, Vec<u8>> {
    (0..180u16)
        .map(|i| (i.to_be_bytes().to_vec(), vec![i as u8; 32]))
        .collect()
}
fn seed(db: &mut PersistentBTree, model: &BTreeMap<Vec<u8>, Vec<u8>>) {
    let batch: Vec<_> = model.iter()
        .map(|(k, v)| Mutation::Put(k.clone(), v.clone())).collect();
    db.batch(&batch).unwrap();
}
fn verify(db: &mut PersistentBTree, model: &BTreeMap<Vec<u8>, Vec<u8>>) {
    let expected: Vec<_> = model.iter()
        .map(|(k, v)| (k.clone(), v.clone())).collect();
    assert_eq!(db.entries().unwrap(), expected);
    assert_eq!(db.range(None, None).unwrap(), expected);
    for (k, v) in model {
        assert_eq!(db.get(k).unwrap(), Some(v.clone()));
    }
}
fn root_info(f: &Fixture) -> (Vec<u64>, Vec<u8>, Vec<u8>, usize) {
    let mut publisher = RootPublisher::open(f.pages(), f.root()).unwrap();
    let root_id = publisher.root().unwrap().root_id;
    let mut node = publisher.read_page(root_id).unwrap();
    let siblings = node.children.clone();
    let separator = node.entries[0].0.clone();
    let mut depth = 1;
    while !node.children.is_empty() {
        node = publisher.read_page(node.children[0]).unwrap();
        depth += 1;
    }
    (siblings, separator, node.entries[0].0.clone(), depth)
}

#[test]
fn leaf_replacement_reuses_unmodified_siblings_after_reopen() {
    let f = Fixture::new();
    let mut store = PersistentBTree::create(f.pages(), f.root()).unwrap();
    let mut oracle = model_180();
    seed(&mut store, &oracle);
    drop(store);
    let (old_siblings, _sep, leftmost, depth) = root_info(&f);
    assert!(old_siblings.len() >= 2 && depth >= 3);
    let before = fs::read(f.pages()).unwrap();
    let mut store = PersistentBTree::open(f.pages(), f.root()).unwrap();
    assert_eq!(store.put(leftmost.clone(), vec![0xEE; 32]).unwrap(),
        oracle.get(&leftmost).cloned());
    oracle.insert(leftmost.clone(), vec![0xEE; 32]);
    let after = fs::read(f.pages()).unwrap();
    assert!(after.starts_with(&before));
    let pages_added = (after.len() - before.len()) as u64 / PAGE;
    assert_eq!(pages_added, depth as u64,
        "single leaf replacement must append exactly one page per path level");
    drop(store);
    let (new_siblings, _, _, _) = root_info(&f);
    assert_ne!(old_siblings[0], new_siblings[0], "modified path must be copied");
    assert_eq!(&old_siblings[1..], &new_siblings[1..],
        "unmodified subtrees must retain durable page IDs");
    let mut store = PersistentBTree::open(f.pages(), f.root()).unwrap();
    verify(&mut store, &oracle);
    println!("TASK_086_LEAF_REPLACEMENT_APPENDED_PAGES={pages_added}");
}

#[test]
fn replacement_of_root_separator_appends_one_page_only() {
    let f = Fixture::new();
    let mut store = PersistentBTree::create(f.pages(), f.root()).unwrap();
    let mut oracle = model_180();
    seed(&mut store, &oracle);
    drop(store);
    let (old_siblings, separator, _, _) = root_info(&f);
    let before = fs::read(f.pages()).unwrap();
    let mut store = PersistentBTree::open(f.pages(), f.root()).unwrap();
    assert_eq!(store.put(separator.clone(), vec![0xAC; 32]).unwrap(),
        oracle.get(&separator).cloned());
    oracle.insert(separator, vec![0xAC; 32]);
    let after = fs::read(f.pages()).unwrap();
    assert!(after.starts_with(&before));
    assert_eq!((after.len() - before.len()) as u64 / PAGE, 1);
    drop(store);
    let (new_siblings, _, _, _) = root_info(&f);
    assert_eq!(old_siblings, new_siblings, "root-only update reuses all children");
    let mut reopened = PersistentBTree::open(f.pages(), f.root()).unwrap();
    verify(&mut reopened, &oracle);
}

#[test]
fn overflow_falls_back_to_size_aware_builder_and_oversized_rejects() {
    let f = Fixture::new();
    let mut store = PersistentBTree::create(f.pages(), f.root()).unwrap();
    let mut oracle = BTreeMap::new();
    for i in 0..5u8 { oracle.insert(vec![i], vec![i; 80]); }
    seed(&mut store, &oracle);
    let before = fs::read(f.pages()).unwrap();
    assert_eq!(store.put(vec![2], vec![0xAB; 3900]).unwrap(), Some(vec![2; 80]));
    oracle.insert(vec![2], vec![0xAB; 3900]);
    assert!(fs::read(f.pages()).unwrap().starts_with(&before));
    let after_fallback = fs::read(f.pages()).unwrap();
    let gen = store.generation();
    assert!(matches!(store.put(vec![2], vec![0xCC; 6000]),
        Err(PersistentError::RecordTooLarge)));
    assert_eq!(store.generation(), gen);
    assert_eq!(fs::read(f.pages()).unwrap(), after_fallback);
    drop(store);
    let mut reopened = PersistentBTree::open(f.pages(), f.root()).unwrap();
    verify(&mut reopened, &oracle);
}

#[test]
fn injected_failure_before_rename_poisoned_writer_reopens_prior_root() {
    let f = Fixture::new();
    let mut store = PersistentBTree::create(f.pages(), f.root()).unwrap();
    let oracle = model_180();
    seed(&mut store, &oracle);
    let old_generation = store.generation();
    let key = 77u16.to_be_bytes().to_vec();
    let outcome = store.batch_with_hook(
        &[Mutation::Put(key.clone(), vec![0xFE; 32])],
        |boundary| if boundary == CommitBoundary::TempSynced {
            Err(io::Error::other("deliberate pre-rename fault"))
        } else { Ok(()) },
    );
    assert!(outcome.is_err());
    assert!(matches!(store.get(&key), Err(PersistentError::Poisoned)));
    drop(store);
    let mut reopened = PersistentBTree::open(f.pages(), f.root()).unwrap();
    assert_eq!(reopened.generation(), old_generation);
    verify(&mut reopened, &oracle);
}

#[test]
fn kill_worker_before_rename() {
    if std::env::var("TASK086_CHILD").ok().as_deref() != Some("1") {
        return;
    }
    let dir = PathBuf::from(std::env::var_os("TASK086_DIR").unwrap());
    let mut db = PersistentBTree::open(dir.join("pages"), dir.join("root")).unwrap();
    let marker = dir.join("temp_synced");
    let key = 1u16.to_be_bytes().to_vec();
    let _ = db.batch_with_hook(
        &[Mutation::Put(key, vec![0xEA; 32])],
        |boundary| {
            if boundary == CommitBoundary::TempSynced {
                fs::write(&marker, b"ready")?;
                loop { std::thread::sleep(Duration::from_secs(1)); }
            }
            Ok(())
        },
    );
    unreachable!("worker must be killed by parent");
}

#[test]
fn actual_subprocess_sigkill_during_replacement_preserves_old_root() {
    let f = Fixture::new();
    let mut store = PersistentBTree::create(f.pages(), f.root()).unwrap();
    let oracle = model_180();
    seed(&mut store, &oracle);
    let prior_generation = store.generation();
    drop(store);
    let mut child = Command::new(std::env::current_exe().unwrap())
        .arg("--exact").arg("kill_worker_before_rename")
        .arg("--nocapture")
        .env("TASK086_CHILD", "1")
        .env("TASK086_DIR", &f.0)
        .spawn().unwrap();
    let marker = f.0.join("temp_synced");
    let mut observed = false;
    for _ in 0..250 {
        if marker.exists() { observed = true; break; }
        if let Some(status) = child.try_wait().unwrap() {
            panic!("kill worker exited before TempSynced: {status}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if !observed { let _ = child.kill(); let _ = child.wait(); }
    assert!(observed, "worker never reached TempSynced");
    // Real SIGKILL on Unix; the manifest was not renamed or acknowledged.
    let killed = Command::new("kill").arg("-9")
        .arg(child.id().to_string()).status().unwrap();
    assert!(killed.success());
    assert!(!child.wait().unwrap().success());
    let mut reopened = PersistentBTree::open(f.pages(), f.root()).unwrap();
    assert_eq!(reopened.generation(), prior_generation);
    verify(&mut reopened, &oracle);
}
