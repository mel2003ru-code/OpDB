use opdb_core::btree_disk::*;
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::process;

fn temp_path(seed: u64) -> std::path::PathBuf {
    env::temp_dir().join(format!("opdb-task093-{}-{}", process::id(), seed))
}

#[test]
fn test_frozen_page_index() {
    let seeds = [0x9E3779B97F4A7C15u64, 0xC6A4A7935BD1E9F5u64];
    let page_counts = [7usize, 13usize];
    for (seed_idx, &seed) in seeds.iter().enumerate() {
        let page_count = page_counts[seed_idx];
        let path = temp_path(seed);
        let mut store = PageStore::create(&path).unwrap();

        let empty_index = store.frozen_index(0).unwrap();
        assert_eq!(empty_index.index_bytes(), 0);
        let mut ids = Vec::new();
        for _ in 0..page_count {
            ids.push(store.allocate_page_id().unwrap());
        }

        assert_eq!(empty_index.offset(ids[0]), None);
        let reserved = store.frozen_index(0).unwrap();
        assert_eq!(reserved.offset(ids[0]), None);
        let mut expected_offsets = BTreeMap::new();
        for (append_idx, &id) in ids.iter().rev().enumerate() {
            let page = DiskPage {
                id,
                generation: 1,
                entries: vec![(id.to_be_bytes().to_vec(), vec![seed as u8])],
                children: vec![],
            };
            store.append_page(&page).unwrap();
            expected_offsets.insert(id, append_idx as u64 * PAGE_SIZE as u64);
        }
        store.sync().unwrap();
        drop(store);

        let mut reopened = PageStore::open(&path).unwrap();

        let index = reopened.frozen_index(64 * 1024 * 1024).unwrap();
        let pair_size = std::mem::size_of::<(u64, u64)>();
        assert_eq!(index.index_bytes(), expected_offsets.len() * pair_size);
        for (&id, &off) in &expected_offsets {
            assert_eq!(index.offset(id), Some(off), "seed {}: offset mismatch for id {}", seed, id);
        }
        assert_eq!(index.offset(999999), None, "seed {}: unappended ID should return None", seed);
        assert_eq!(index.offset(ids[0] + 1000), None, "seed {}: missing ID should return None", seed);

        let exact_budget = expected_offsets.len() * pair_size;
        let exact_index = reopened.frozen_index(exact_budget).unwrap();
        assert_eq!(exact_index.index_bytes(), exact_budget);
        for (&id, &off) in &expected_offsets {
            assert_eq!(exact_index.offset(id), Some(off));
        }

        let before_rejection = fs::read(&path).unwrap();
        assert!(reopened.frozen_index(0).is_err());
        let insufficient = exact_budget.saturating_sub(1);
        assert!(reopened.frozen_index(insufficient).is_err(), "seed {}: insufficient budget should fail", seed);

        let meta_before = fs::metadata(&path).unwrap().len();
        assert!(reopened.frozen_index(64 * 1024 * 1024 + 1).is_err(), "seed {}: oversized budget should fail", seed);
        let meta_after = fs::metadata(&path).unwrap().len();
        assert_eq!(meta_before, meta_after, "seed {}: file size unchanged after rejection", seed);

        assert_eq!(fs::read(&path).unwrap(), before_rejection);
        let old_index = reopened.frozen_index(64 * 1024 * 1024).unwrap();
        let new_id = reopened.allocate_page_id().unwrap();
        assert_eq!(new_id, ids[page_count - 1] + 1);
        assert_eq!(reopened.frozen_index(exact_budget).unwrap().offset(new_id), None);
        let new_page = DiskPage {
            id: new_id,
            generation: 1,
            entries: vec![(new_id.to_be_bytes().to_vec(), vec![seed as u8])],
            children: vec![],
        };
        reopened.append_page(&new_page).unwrap();
        reopened.sync().unwrap();

        assert_eq!(old_index.offset(new_id), None, "seed {}: old clone should not see new page", seed);
        let fresh_index = reopened.frozen_index(64 * 1024 * 1024).unwrap();
        assert_eq!(fresh_index.offset(new_id), Some(expected_offsets.len() as u64 * PAGE_SIZE as u64), "seed {}: fresh index should see new page", seed);

        let old_clone = old_index.clone();
        let another_new_id = reopened.allocate_page_id().unwrap();
        let another_page = DiskPage {
            id: another_new_id,
            generation: 1,
            entries: vec![(another_new_id.to_be_bytes().to_vec(), vec![seed as u8])],
            children: vec![],
        };
        reopened.append_page(&another_page).unwrap();
        reopened.sync().unwrap();

        assert_eq!(old_index.offset(another_new_id), None, "seed {}: original old index should not see another new page", seed);
        assert_eq!(old_clone.offset(another_new_id), None, "seed {}: cloned old index should not see another new page", seed);

        expected_offsets.insert(new_id, page_count as u64 * PAGE_SIZE as u64);
        expected_offsets.insert(another_new_id, (page_count + 1) as u64 * PAGE_SIZE as u64);
        let grown = reopened.frozen_index(64 * 1024 * 1024).unwrap();
        for (&id, &offset) in &expected_offsets {
            assert_eq!(grown.offset(id), Some(offset));
            if id < new_id {
                assert_eq!(old_clone.offset(id), Some(offset));
            }
        }
        let ids_after = reopened.allocate_page_id().unwrap();
        assert_eq!(ids_after, another_new_id + 1, "seed {}: next ID equals max previous + 1", seed);

        drop(reopened);
        fs::remove_file(&path).ok();
        println!("seed {}: checked {} pages", seed, expected_offsets.len());
    }
}
