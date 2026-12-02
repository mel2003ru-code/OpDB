use opdb_core::btree_disk::{DiskPage, PageStore, PageStoreError};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(std::path::PathBuf);

impl Temp {
    fn new(label: &str) -> Self {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        Self(std::env::temp_dir().join(format!(
            "opdb-review-238-{label}-{}-{stamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn page(id: u64, index: u8) -> DiskPage {
    DiskPage {
        id,
        generation: 1,
        entries: vec![(vec![0xff, index], vec![index; 7])],
        children: vec![],
    }
}

#[test]
fn reverse_append_reopen_uses_independent_map_and_external_length_change_fails_closed() {
    let file = Temp::new("order");
    let mut store = PageStore::create(&file.0).unwrap();
    let ids: Vec<u64> = (0..4)
        .map(|_| store.allocate_page_id().unwrap())
        .collect();
    let mut oracle = BTreeMap::new();

    for index in (0..ids.len()).rev() {
        let expected = page(ids[index], index as u8);
        store.append_page(&expected).unwrap();
        oracle.insert(ids[index], expected);
    }
    store.sync().unwrap();
    drop(store);

    let mut reopened = PageStore::open(&file.0).unwrap();
    for (id, expected) in &oracle {
        assert_eq!(&reopened.read_page(*id).unwrap(), expected);
    }
    assert_eq!(reopened.allocate_page_id().unwrap(), 5);
    drop(reopened);

    let damaged = Temp::new("outside-write");
    let mut guarded = PageStore::create(&damaged.0).unwrap();
    let first = guarded.allocate_page_id().unwrap();
    guarded.append_page(&page(first, 1)).unwrap();
    let second = guarded.allocate_page_id().unwrap();

    let mut outside = OpenOptions::new().append(true).open(&damaged.0).unwrap();
    outside.write_all(&[0x5a]).unwrap();
    outside.sync_all().unwrap();
    drop(outside);

    assert!(matches!(
        guarded.append_page(&page(second, 2)),
        Err(PageStoreError::UnexpectedFileLength { .. })
    ));
    assert!(matches!(
        guarded.allocate_page_id(),
        Err(PageStoreError::Failed)
    ));
}