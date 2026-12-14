#![cfg(unix)]

use opdb_core::btree_disk::*;
use std::collections::BTreeMap;
use std::fs;
use std::thread;

#[test]
fn test_parallel_positional_reads() {
    for seed in [7u64, 11] {
        let path = std::env::temp_dir().join(format!("opdb-par-{}-{}", std::process::id(), seed));
        let mut store = PageStore::create(&path).unwrap();
        let mut ids = Vec::new();
        for _ in 0..seed {
            ids.push(store.allocate_page_id().unwrap());
        }
        let mut expected = BTreeMap::new();
        for &id in ids.iter().rev() {
            let page = DiskPage {
                id,
                generation: 1,
                entries: vec![(id.to_be_bytes().to_vec(), vec![1])],
                children: vec![],
            };
            store.append_page(&page).unwrap();
            expected.insert(id, page);
        }
        store.sync().unwrap();
        drop(store);

        let mut store = PageStore::open(&path).unwrap();
        store.configure_cache(CachePolicy::Lru, 65536).unwrap();

        for &id in expected.keys() {
            store.read_page(id).unwrap();
        }
        let stats_before = store.cache_stats();

        assert!(store.read_page_at(u64::MAX).is_err());

        let store_ref = &store;
        let expected_ref = &expected;
        thread::scope(|s| {
            s.spawn(|| {
                for (&id, page) in expected_ref {
                    let read_page = store_ref.read_page_at(id).unwrap();
                    assert_eq!(read_page, *page);
                }
            });
            s.spawn(|| {
                for (&id, page) in expected_ref {
                    let read_page = store_ref.read_page_at(id).unwrap();
                    assert_eq!(read_page, *page);
                }
            });
        });

        assert_eq!(store.cache_stats(), stats_before);

        for &id in expected.keys() {
            store.read_page(id).unwrap();
        }
        let new_id = store.allocate_page_id().unwrap();
        let new_page = DiskPage {
            id: new_id,
            generation: 1,
            entries: vec![(new_id.to_be_bytes().to_vec(), vec![1])],
            children: vec![],
        };
        store.append_page(&new_page).unwrap();
        store.read_page(new_id).unwrap();

        drop(store);
        fs::remove_file(&path).ok();
    }
    eprintln!("Seeds: 7, 11; Parallel checked reads: 36");
}

#[test]
fn test_positional_read_faults() {
    for fault in 0..3 {
        let path = std::env::temp_dir().join(format!("opdb-fault-{}-{}", fault, std::process::id()));
        let mut store = PageStore::create(&path).unwrap();
        let id1 = store.allocate_page_id().unwrap();
        let id2 = store.allocate_page_id().unwrap();
        let page1 = DiskPage {
            id: id1,
            generation: 1,
            entries: vec![(id1.to_be_bytes().to_vec(), vec![1])],
            children: vec![],
        };
        let page2 = DiskPage {
            id: id2,
            generation: 1,
            entries: vec![(id2.to_be_bytes().to_vec(), vec![1])],
            children: vec![],
        };
        store.append_page(&page1).unwrap();
        store.append_page(&page2).unwrap();
        store.sync().unwrap();

        let mut bytes = fs::read(&path).unwrap();
        match fault {
            0 => bytes[100] ^= 1,
            1 => bytes.copy_within(PAGE_SIZE..2 * PAGE_SIZE, 0),
            _ => bytes.truncate(PAGE_SIZE - 1),
        }
        fs::write(&path, bytes).unwrap();

        assert!(store.read_page_at(id1).is_err());

        drop(store);
        fs::remove_file(&path).ok();
    }
}
