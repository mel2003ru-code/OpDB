use super::*;

#[test]
fn logical_manifest_owner_drop_releases_lock_despite_duplicate_descriptor() {
    let home = std::env::temp_dir().join(format!("opdb089-root-{}", std::process::id()));
    std::fs::create_dir(&home).unwrap();
    let pages = home.join("pages");
    let root = home.join("root");
    let mut owner = RootPublisher::create(&pages, &root).unwrap();
    let id = owner.allocate_page_id().unwrap();
    let page = DiskPage { id, generation: 1, entries: vec![(b"k".to_vec(), b"v".to_vec())], children: vec![] };
    owner.publish(&[page.clone()], id).unwrap();
    let duplicate = owner._owner_lock.try_clone().unwrap();
    assert!(matches!(RootPublisher::open(&pages, &root), Err(ManifestError::Busy)));
    drop(owner);
    let mut next = RootPublisher::open(&pages, &root).expect("manifest owner lock must be released on drop");
    assert_eq!(next.read_page(id).unwrap(), page);
    drop(duplicate);
    assert!(matches!(RootPublisher::open(&pages, &root), Err(ManifestError::Busy)));
    drop(next);
    assert!(RootPublisher::open(&pages, &root).is_ok());
    std::fs::remove_dir_all(home).unwrap();
}
