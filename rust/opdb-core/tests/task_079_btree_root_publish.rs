#![cfg(unix)]

use opdb_core::btree_disk::DiskPage;
use opdb_core::btree_manifest::{
    decode_manifest, encode_manifest, CommitBoundary, ManifestError, RootManifest, RootPublisher,
};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "opdb-task079-{}-{}-{}", std::process::id(),
            std::thread::current().name().unwrap_or("test").replace(":", "_"), n
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn pages(&self) -> PathBuf { self.0.join("pages.bin") }
    fn manifest(&self) -> PathBuf { self.0.join("root.manifest") }
}
impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn root_page(db: &mut RootPublisher, generation: u64,
    oracle: &BTreeMap<Vec<u8>, Vec<u8>>) -> DiskPage
{
    DiskPage {
        id: db.allocate_page_id().unwrap(),
        generation,
        entries: oracle.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        children: vec![],
    }
}

fn model_1() -> BTreeMap<Vec<u8>, Vec<u8>> {
    [(vec![], vec![0]), (vec![0, 255], vec![]), (vec![255], vec![7, 0])]
        .into_iter().collect()
}
fn model_2() -> BTreeMap<Vec<u8>, Vec<u8>> {
    [(vec![], vec![11]), (vec![0, 255], vec![23]), (vec![3, 0], vec![])]
        .into_iter().collect()
}
fn read_root(db: &mut RootPublisher) -> BTreeMap<Vec<u8>, Vec<u8>> {
    let manifest = db.root().unwrap();
    db.read_page(manifest.root_id).unwrap().entries.into_iter().collect()
}

#[test]
fn manifest_codec_rejects_bad_length_version_checksum_and_zero_ids() {
    let good = RootManifest { generation: 7, root_id: 21 };
    let bytes = encode_manifest(good).unwrap();
    assert_eq!(decode_manifest(&bytes).unwrap(), good);
    assert!(matches!(decode_manifest(&bytes[..31]), Err(ManifestError::BadLength)));
    let mut corrupt = bytes;
    corrupt[21] ^= 0x80;
    assert!(matches!(decode_manifest(&corrupt), Err(ManifestError::Checksum)));
    let mut version = bytes;
    version[8..12].copy_from_slice(&123u32.to_le_bytes());
    assert!(matches!(decode_manifest(&version), Err(ManifestError::UnsupportedVersion(123))));
    assert!(matches!(
        encode_manifest(RootManifest { generation: 0, root_id: 1 }),
        Err(ManifestError::Malformed)
    ));
    assert!(matches!(
        encode_manifest(RootManifest { generation: 1, root_id: 0 }),
        Err(ManifestError::Malformed)
    ));
}

#[test]
fn two_published_generations_reopen_against_independent_btreemap() {
    let f = Fixture::new();
    let mut db = RootPublisher::create(f.pages(), f.manifest()).unwrap();
    let expected1 = model_1();
    let page1 = root_page(&mut db, 1, &expected1);
    let initial = db.publish(&[page1.clone()], page1.id).unwrap();
    assert_eq!(initial, RootManifest { generation: 1, root_id: page1.id });
    assert_eq!(read_root(&mut db), expected1);

    let expected2 = model_2();
    let page2 = root_page(&mut db, 2, &expected2);
    let next = db.publish(&[page2.clone()], page2.id).unwrap();
    assert_eq!(next, RootManifest { generation: 2, root_id: page2.id });
    assert_eq!(read_root(&mut db), expected2);
    assert_eq!(db.read_page(page1.id).unwrap(), page1, "COW pages never overwritten");
    drop(db);

    let mut reopened = RootPublisher::open(f.pages(), f.manifest()).unwrap();
    assert_eq!(reopened.root(), Some(next));
    assert_eq!(read_root(&mut reopened), expected2);
    assert_eq!(reopened.read_page(page1.id).unwrap(), page1);
}

#[test]
fn exact_publication_boundary_order_is_observable() {
    let f = Fixture::new();
    let mut db = RootPublisher::create(f.pages(), f.manifest()).unwrap();
    let page = root_page(&mut db, 1, &model_1());
    let mut stages = Vec::new();
    db.publish_with_hook(&[page.clone()], page.id, |stage| {
        stages.push(stage);
        Ok(())
    }).unwrap();
    assert_eq!(stages, vec![
        CommitBoundary::PagesWritten, CommitBoundary::DataSynced,
        CommitBoundary::TempWritten, CommitBoundary::TempSynced,
        CommitBoundary::Renamed, CommitBoundary::DirectorySynced
    ]);
}

#[test]
fn injected_failure_at_every_boundary_never_acknowledges_and_poison_writer() {
    use CommitBoundary::*;
    for fail_at in [PagesWritten, DataSynced, TempWritten, TempSynced, Renamed, DirectorySynced] {
        let f = Fixture::new();
        let mut db = RootPublisher::create(f.pages(), f.manifest()).unwrap();
        let old_model = model_1();
        let old_page = root_page(&mut db, 1, &old_model);
        let old_manifest = db.publish(&[old_page.clone()], old_page.id).unwrap();

        let new_model = model_2();
        let new_page = root_page(&mut db, 2, &new_model);
        let result = db.publish_with_hook(&[new_page.clone()], new_page.id, |stage| {
            if stage == fail_at {
                Err(io::Error::other("injected boundary failure"))
            } else { Ok(()) }
        });
        assert!(result.is_err(), "must not acknowledge at {fail_at:?}");
        assert!(matches!(db.allocate_page_id(), Err(ManifestError::Failed)));
        assert!(matches!(db.read_page(old_page.id), Err(ManifestError::Failed)));
        assert!(matches!(
            db.publish(&[new_page.clone()], new_page.id),
            Err(ManifestError::Failed)
        ));
        drop(db);

        let mut reopened = RootPublisher::open(f.pages(), f.manifest()).unwrap();
        let visible_new = matches!(fail_at, Renamed | DirectorySynced);
        assert_eq!(
            reopened.root().unwrap(),
            if visible_new {
                RootManifest { generation: 2, root_id: new_page.id }
            } else { old_manifest },
            "published generation after {fail_at:?}"
        );
        assert_eq!(
            read_root(&mut reopened),
            if visible_new { new_model } else { old_model }
        );
    }
}

#[test]
fn corrupt_or_truncated_manifest_fails_closed_on_reopen() {
    let f = Fixture::new();
    let mut db = RootPublisher::create(f.pages(), f.manifest()).unwrap();
    let page = root_page(&mut db, 1, &model_1());
    db.publish(&[page.clone()], page.id).unwrap();
    drop(db);
    let bytes = fs::read(f.manifest()).unwrap();
    let mut corrupt = bytes.clone();
    corrupt[20] ^= 0x01;
    fs::write(f.manifest(), corrupt).unwrap();
    assert!(matches!(
        RootPublisher::open(f.pages(), f.manifest()),
        Err(ManifestError::Checksum)
    ));
    fs::write(f.manifest(), &bytes[..12]).unwrap();
    assert!(matches!(
        RootPublisher::open(f.pages(), f.manifest()),
        Err(ManifestError::BadLength)
    ));
}

#[test]
fn invalid_generation_or_missing_root_does_not_publish() {
    let f = Fixture::new();
    let mut db = RootPublisher::create(f.pages(), f.manifest()).unwrap();
    let mut page = root_page(&mut db, 1, &model_1());
    page.generation = 9;
    assert!(matches!(
        db.publish(&[page.clone()], page.id), Err(ManifestError::Malformed)
    ));
    assert!(!f.manifest().exists());
    page.generation = 1;
    assert!(matches!(
        db.publish(&[page.clone()], page.id + 1), Err(ManifestError::Malformed)
    ));
    assert!(!f.manifest().exists());
    db.publish(&[page.clone()], page.id).unwrap();
}


#[test]
fn separate_page_files_cannot_concurrently_publish_the_same_manifest() {
    let f = Fixture::new();
    let first = RootPublisher::create(f.pages(), f.manifest()).unwrap();
    let contender = RootPublisher::create(f.0.join("other-pages"), f.manifest());
    assert!(matches!(contender, Err(ManifestError::Busy)));
    drop(first);
    // Previous owner dropped, manifest still absent: a new owner can open.
    // The original page path already exists, so it cannot be re-created.
    let contender = RootPublisher::create(f.0.join("other-pages"), f.manifest());
    assert!(contender.is_ok());
}
