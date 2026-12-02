use opdb_core::btree_disk::{DiskPage, PageStore, PageStoreError, PAGE_SIZE};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn path(label: &str) -> std::path::PathBuf {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    std::env::temp_dir().join(format!("opdb-task078-{label}-{}-{stamp}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)))
}

fn page(id: u64, key: u8, value: u8) -> DiskPage {
    DiskPage { id, generation: 1, entries: vec![(vec![key], vec![value])], children: vec![] }
}

fn remove(path: &std::path::Path) {
    let _ = fs::remove_file(path);
}

#[test]
fn appends_syncs_and_reopens_pages_against_an_independent_id_map() {
    let file = path("reopen");
    let mut store = PageStore::create(&file).unwrap();
    let mut expected = BTreeMap::new();
    for (key, value) in [(7, 70), (2, 20), (9, 90)] {
        let id = store.allocate_page_id().unwrap();
        let page = page(id, key, value);
        assert!(store.append_page(&page).is_ok());
        expected.insert(id, page);
    }
    store.sync().unwrap();
    drop(store);

    let mut reopened = PageStore::open(&file).unwrap();
    for (id, model_page) in expected {
        assert_eq!(reopened.read_page(id).unwrap(), model_page);
    }
    assert_eq!(fs::metadata(&file).unwrap().len(), (3 * PAGE_SIZE) as u64);
    drop(reopened);
    remove(&file);
}

#[test]
fn rejects_duplicate_ids_even_when_the_file_was_written_outside_the_store() {
    let file = path("duplicate");
    let mut store = PageStore::create(&file).unwrap();
    let id = store.allocate_page_id().unwrap();
    store.append_page(&page(id, 1, 2)).unwrap();
    store.sync().unwrap();
    drop(store);
    let mut raw = OpenOptions::new().append(true).open(&file).unwrap();
    let mut bytes = vec![0; PAGE_SIZE];
    OpenOptions::new().read(true).open(&file).unwrap().read_exact(&mut bytes).unwrap();
    raw.write_all(&bytes).unwrap();
    raw.sync_all().unwrap();
    assert!(matches!(PageStore::open(&file), Err(PageStoreError::DuplicatePageId(_))));
    remove(&file);
}

#[test]
fn rejects_arbitrary_page_corruption_and_truncated_tail() {
    let corrupt = path("corrupt");
    let mut store = PageStore::create(&corrupt).unwrap();
    let id = store.allocate_page_id().unwrap();
    store.append_page(&page(id, 3, 4)).unwrap();
    store.sync().unwrap();
    drop(store);
    let mut raw = OpenOptions::new().read(true).write(true).open(&corrupt).unwrap();
    raw.seek(SeekFrom::Start(127)).unwrap();
    let mut byte = [0];
    raw.read_exact(&mut byte).unwrap();
    byte[0] ^= 0x40;
    raw.seek(SeekFrom::Start(127)).unwrap();
    raw.write_all(&byte).unwrap();
    raw.sync_all().unwrap();
    assert!(matches!(PageStore::open(&corrupt), Err(PageStoreError::Page(_))));
    remove(&corrupt);

    let truncated = path("truncated");
    let mut store = PageStore::create(&truncated).unwrap();
    let id = store.allocate_page_id().unwrap();
    store.append_page(&page(id, 5, 6)).unwrap();
    store.sync().unwrap();
    drop(store);
    OpenOptions::new().write(true).open(&truncated).unwrap().set_len(PAGE_SIZE as u64 - 1).unwrap();
    assert!(matches!(PageStore::open(&truncated), Err(PageStoreError::TruncatedTail { .. })));
    remove(&truncated);
}

#[test]
fn only_one_live_store_owner_can_open_a_page_file() {
    let file = path("owner");
    let first = PageStore::create(&file).unwrap();
    assert!(matches!(PageStore::open(&file), Err(PageStoreError::Busy)));
    drop(first);
    let second = PageStore::open(&file).unwrap();
    drop(second);
    remove(&file);
}

#[test]
fn rejects_existing_files_and_unallocated_or_repeated_page_ids() {
    let file = path("unexpected");
    fs::write(&file, b"not an OpDB page file").unwrap();
    assert!(matches!(PageStore::create(&file), Err(PageStoreError::Io(_))));
    assert!(matches!(PageStore::open(&file), Err(PageStoreError::TruncatedTail { .. })));
    remove(&file);

    let file = path("ids");
    let mut store = PageStore::create(&file).unwrap();
    assert!(matches!(store.append_page(&page(1, 1, 1)), Err(PageStoreError::UnallocatedPageId(1))));
    let id = store.allocate_page_id().unwrap();
    store.append_page(&page(id, 1, 1)).unwrap();
    assert!(matches!(store.append_page(&page(id, 2, 2)), Err(PageStoreError::DuplicatePageId(_))));
    drop(store);
    remove(&file);
}
