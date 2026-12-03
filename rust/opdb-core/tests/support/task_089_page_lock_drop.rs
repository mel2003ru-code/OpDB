use super::*;

#[test]
fn logical_page_owner_drop_releases_lock_despite_duplicate_descriptor() {
    let path = std::env::temp_dir().join(format!("opdb089-pages-{}", std::process::id()));
    let owner = PageStore::create(&path).unwrap();
    // dup shares the open file description, as transient fork inheritance does.
    let duplicate = owner.file.try_clone().unwrap();
    assert!(matches!(PageStore::open(&path), Err(PageStoreError::Busy)));
    drop(owner);
    let next = PageStore::open(&path).expect("closed owner must not retain its lock through dup");
    assert!(matches!(PageStore::open(&path), Err(PageStoreError::Busy)));
    drop(duplicate);
    assert!(matches!(PageStore::open(&path), Err(PageStoreError::Busy)));
    drop(next);
    assert!(PageStore::open(&path).is_ok());
    std::fs::remove_file(path).unwrap();
}
