#![cfg(unix)]

// Independent-style recovery tests on real files. Subprocess tests use
// Child::kill (SIGKILL on Unix), not a simulated return from the commit hook.
use opdb_core::btree_disk::{DiskPage, PageStore, PageStoreError};
use opdb_core::btree_manifest::{
    encode_manifest, CommitBoundary, ManifestError, RootManifest, RootPublisher,
};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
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
        let path = std::env::temp_dir().join(format!(
            "opdb-task080-{}-{n}", std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn pages(&self) -> PathBuf { self.0.join("pages.bin") }
    fn manifest(&self) -> PathBuf { self.0.join("manifest") }
}
impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn leaf(id: u64, generation: u64, pairs: &[(&[u8], &[u8])]) -> DiskPage {
    DiskPage {
        id, generation,
        entries: pairs.iter().map(|(k, v)| (k.to_vec(), v.to_vec())).collect(),
        children: Vec::new(),
    }
}

fn read_model(db: &mut RootPublisher) -> BTreeMap<Vec<u8>, Vec<u8>> {
    fn visit(db: &mut RootPublisher, id: u64, out: &mut BTreeMap<Vec<u8>, Vec<u8>>) {
        let page = db.read_page(id).unwrap();
        for (k, v) in page.entries { assert!(out.insert(k, v).is_none()); }
        for child in page.children { visit(db, child, out); }
    }
    let mut result = BTreeMap::new();
    let root_id = db.root().unwrap().root_id;
    visit(db, root_id, &mut result);
    result
}

#[test]
fn valid_multiple_level_tree_matches_independently_constructed_model() {
    let f = Fixture::new();
    let mut db = RootPublisher::create(f.pages(), f.manifest()).unwrap();
    let a = db.allocate_page_id().unwrap();
    let b = db.allocate_page_id().unwrap();
    let root = db.allocate_page_id().unwrap();
    let left = leaf(a, 1, &[(b"a", b"alpha"), (b"d", b"delta")]);
    let right = leaf(b, 1, &[(b"z", b"zed")]);
    let center = DiskPage {
        id: root, generation: 1,
        entries: vec![(b"m".to_vec(), b"median".to_vec())],
        children: vec![a, b],
    };
    db.publish(&[left, right, center], root).unwrap();
    drop(db);
    let mut db = RootPublisher::open(f.pages(), f.manifest()).unwrap();
    let expected: BTreeMap<Vec<u8>, Vec<u8>> = [
        (b"a".to_vec(), b"alpha".to_vec()),
        (b"d".to_vec(), b"delta".to_vec()),
        (b"m".to_vec(), b"median".to_vec()),
        (b"z".to_vec(), b"zed".to_vec()),
    ].into_iter().collect();
    assert_eq!(read_model(&mut db), expected);
}

#[test]
fn reject_cycle_shared_child_missing_page_and_separator_violation() {
    for case in 0..4 {
        let f = Fixture::new();
        let mut db = RootPublisher::create(f.pages(), f.manifest()).unwrap();
        let a = db.allocate_page_id().unwrap();
        let b = db.allocate_page_id().unwrap();
        let root = db.allocate_page_id().unwrap();
        let c = db.allocate_page_id().unwrap();

        let mut left = leaf(a, 1, &[(b"a", b"1")]);
        let right = leaf(b, 1, &[(b"z", b"1")]);
        let spare = leaf(c, 1, &[]);
        let mut center = DiskPage {
            id: root, generation: 1,
            entries: vec![(b"m".to_vec(), b"middle".to_vec())],
            children: vec![a, b],
        };
        match case {
            0 => { // a -> root -> a, topology cycle
                left.entries = vec![(b"b".to_vec(), b"1".to_vec())];
                left.children = vec![root, c];
            }
            1 => center.children = vec![a, a],
            2 => center.children = vec![a, 90_000],
            3 => left.entries = vec![(b"x".to_vec(), b"1".to_vec())],
            _ => unreachable!(),
        }
        db.publish(&[left, right, center, spare], root).unwrap();
        drop(db);
        let reopened = RootPublisher::open(f.pages(), f.manifest());
        assert!(reopened.is_err(), "case {case}: damaged graph accepted");
        assert!(f.manifest().exists(), "damaged committed data must remain");
    }
}

#[test]
fn child_from_future_generation_and_corrupted_committed_page_are_rejected() {
    let f = Fixture::new();
    // Build an on-disk anomaly with the lower-level codec. The production
    // publisher intentionally refuses to create such a malformed generation.
    let mut store = PageStore::create(f.pages()).unwrap();
    let child_id = store.allocate_page_id().unwrap();
    let right_id = store.allocate_page_id().unwrap();
    let root_id = store.allocate_page_id().unwrap();
    store.append_page(&leaf(child_id, 2, &[(b"a", b"1")])).unwrap();
    store.append_page(&leaf(right_id, 1, &[(b"z", b"1")])).unwrap();
    let root = DiskPage {
        id: root_id, generation: 1,
        entries: vec![(b"m".to_vec(), b"2".to_vec())],
        children: vec![child_id, right_id],
    };
    store.append_page(&root).unwrap();
    store.sync().unwrap();
    drop(store);
    fs::write(f.manifest(), encode_manifest(RootManifest {
        generation: 1, root_id
    }).unwrap()).unwrap();
    assert!(matches!(
        RootPublisher::open(f.pages(), f.manifest()),
        Err(ManifestError::InvalidGraph { .. })
    ), "future-generation committed child must be rejected");

    // Corruption of any committed page must block reopening, not reset state.
    let mut file = OpenOptions::new().read(true).write(true).open(f.pages()).unwrap();
    file.seek(SeekFrom::Start(46)).unwrap();
    file.write_all(&[0xFE]).unwrap();
    file.sync_all().unwrap();
    drop(file);
    assert!(RootPublisher::open(f.pages(), f.manifest()).is_err());
    assert!(f.pages().exists() && f.manifest().exists());
}

#[test]
fn truncated_published_page_and_missing_manifest_fail_closed() {
    let f = Fixture::new();
    let mut db = RootPublisher::create(f.pages(), f.manifest()).unwrap();
    let id = db.allocate_page_id().unwrap();
    db.publish(&[leaf(id, 1, &[(b"r", b"1")])], id).unwrap();
    drop(db);
    OpenOptions::new().write(true).open(f.pages()).unwrap()
        .set_len(4095).unwrap();
    let reopen_error = RootPublisher::open(f.pages(), f.manifest())
        .err().expect("truncated committed page must not reopen");
    assert!(
        matches!(reopen_error, ManifestError::Pages(PageStoreError::TruncatedTail { .. })),
        "unexpected truncated-page error: {reopen_error:?}"
    );
    fs::remove_file(f.manifest()).unwrap();
    assert!(RootPublisher::open(f.pages(), f.manifest()).is_err());
    assert!(f.pages().exists());
}

#[test]
fn generation_overflow_cannot_be_accepted() {
    let f = Fixture::new();
    // Prepare a valid highest-generation committed state using the page
    // codec directly, without calling the publication API under test.
    let mut pages = PageStore::create(f.pages()).unwrap();
    let id = pages.allocate_page_id().unwrap();
    pages.append_page(&leaf(id, u64::MAX, &[(b"x", b"v")])).unwrap();
    pages.sync().unwrap();
    drop(pages);
    let bytes = encode_manifest(RootManifest { generation: u64::MAX, root_id: id }).unwrap();
    let mut manifest = File::create(f.manifest()).unwrap();
    manifest.write_all(&bytes).unwrap();
    manifest.sync_all().unwrap();
    File::open(&f.0).unwrap().sync_all().unwrap();
    drop(manifest);
    let mut db = RootPublisher::open(f.pages(), f.manifest()).unwrap();
    let next = db.allocate_page_id().unwrap();
    let candidate = leaf(next, u64::MAX, &[(b"x", b"next")]);
    assert!(matches!(
        db.publish(&[candidate], next), Err(ManifestError::GenerationExhausted)
    ));
    assert_eq!(db.root().unwrap().generation, u64::MAX);
}

// Only the subprocess exercises this test body. A real external parent
// sends SIGKILL while it is parked at an exact commit boundary.
#[test]
fn kill_subprocess_worker() {
    let home = match std::env::var_os("OPDB_TASK080_HOME") {
        Some(p) => PathBuf::from(p),
        None => return,
    };
    let stage: usize = std::env::var("OPDB_TASK080_STAGE").unwrap().parse().unwrap();
    let stages = [
        CommitBoundary::PagesWritten, CommitBoundary::DataSynced,
        CommitBoundary::TempWritten, CommitBoundary::TempSynced,
        CommitBoundary::Renamed, CommitBoundary::DirectorySynced,
    ];
    let mut db = RootPublisher::open(home.join("pages.bin"), home.join("manifest")).unwrap();
    let id = db.allocate_page_id().unwrap();
    let page = leaf(id, 2, &[(b"k", b"after")]);
    db.publish_with_hook(&[page], id, |boundary| {
        if boundary == stages[stage] {
            fs::write(home.join("ready"), format!("{stage}")).unwrap();
            loop { thread::park_timeout(Duration::from_secs(30)); }
        }
        Ok(())
    }).unwrap();
}

#[test]
fn actual_subprocess_sigkill_each_commit_boundary_preserves_acknowledged_root() {
    for stage in 0..6 {
        let f = Fixture::new();
        let mut db = RootPublisher::create(f.pages(), f.manifest()).unwrap();
        let id = db.allocate_page_id().unwrap();
        db.publish(&[leaf(id, 1, &[(b"k", b"before")])], id).unwrap();
        drop(db);

        let mut child = Command::new(std::env::current_exe().unwrap())
            .arg("--exact").arg("kill_subprocess_worker").arg("--nocapture")
            .env("OPDB_TASK080_HOME", &f.0)
            .env("OPDB_TASK080_STAGE", format!("{stage}"))
            .stdout(Stdio::null()).stderr(Stdio::null())
            .spawn().unwrap();
        let start = Instant::now();
        while !f.0.join("ready").exists() && start.elapsed() < Duration::from_secs(10) {
            assert!(child.try_wait().unwrap().is_none(), "worker exited prematurely at {stage}");
            thread::sleep(Duration::from_millis(10));
        }
        assert!(f.0.join("ready").exists(), "worker did not hit stage {stage}");
        child.kill().unwrap(); // SIGKILL on Unix.
        assert!(!child.wait().unwrap().success());
        let mut reopened = RootPublisher::open(f.pages(), f.manifest()).unwrap();
        let outcome = read_model(&mut reopened);
        let expected = if stage >= 4 { b"after".to_vec() } else { b"before".to_vec() };
        assert_eq!(outcome.get(b"k".as_slice()), Some(&expected), "stage {stage}");
        assert_eq!(reopened.root().unwrap().generation, if stage >= 4 { 2 } else { 1 });
        // A killed write never reported success to the caller. A visible
        // new root after rename is possible even before directory fsync;
        // this is not a power-loss durability guarantee.
        drop(reopened);
    }
}
