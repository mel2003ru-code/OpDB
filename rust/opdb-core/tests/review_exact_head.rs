#![cfg(unix)]
// Separately authored verification of cross-generation immutable child reuse,
// binary separator keys and fail-closed corruption. Not part of TASK-080 PR.
use opdb_core::btree_disk::DiskPage;
use opdb_core::btree_manifest::RootPublisher;
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicU64, Ordering};
static N: AtomicU64 = AtomicU64::new(0);

#[test]
fn older_child_generation_and_binary_separator_model_oracle() {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let home = std::env::temp_dir().join(format!("opdb-review-241-{}-{n}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let pages = home.join("pages");
    let manifest = home.join("root");
    let mut db = RootPublisher::create(&pages, &manifest).unwrap();
    let left_id = db.allocate_page_id().unwrap();
    let left = DiskPage {
        id: left_id, generation: 1,
        entries: vec![(vec![0, 0], vec![1]), (vec![0, 255], vec![2])],
        children: vec![],
    };
    db.publish(&[left], left_id).unwrap();
    let right_id = db.allocate_page_id().unwrap();
    let root_id = db.allocate_page_id().unwrap();
    let right = DiskPage {
        id: right_id, generation: 2,
        entries: vec![(vec![255], vec![9])], children: vec![],
    };
    let root = DiskPage {
        id: root_id, generation: 2,
        entries: vec![(vec![127], vec![7])],
        children: vec![left_id, right_id],
    };
    db.publish(&[right, root], root_id).unwrap();
    drop(db);
    let mut db = RootPublisher::open(&pages, &manifest).unwrap();
    let root = db.read_page(db.root().unwrap().root_id).unwrap();
    let mut actual = BTreeMap::new();
    actual.extend(root.entries);
    for id in root.children {
        actual.extend(db.read_page(id).unwrap().entries);
    }
    let expected: BTreeMap<Vec<u8>, Vec<u8>> = [
        (vec![0, 0], vec![1]), (vec![0, 255], vec![2]),
        (vec![127], vec![7]), (vec![255], vec![9]),
    ].into_iter().collect();
    assert_eq!(actual, expected);
    drop(db);

    // Flip a byte in a published (reachable) page; a reopened database
    // must error and the diagnostic files must remain present.
    let mut f = OpenOptions::new().write(true).open(&pages).unwrap();
    f.seek(SeekFrom::Start(43)).unwrap();
    f.write_all(&[0xAA]).unwrap();
    f.sync_all().unwrap();
    drop(f);
    assert!(RootPublisher::open(&pages, &manifest).is_err());
    assert!(pages.exists() && manifest.exists());
    fs::remove_dir_all(&home).unwrap();
}
