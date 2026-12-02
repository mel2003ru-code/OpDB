#![cfg(unix)]

// Independent TASK-079 check on a review-only branch. This is intentionally
// outside the task PR and uses a different deterministic operation trace.
use opdb_core::btree_disk::DiskPage;
use opdb_core::btree_manifest::{CommitBoundary, RootPublisher};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};

static DIR: AtomicU64 = AtomicU64::new(0);

#[test]
fn independent_seventy_three_generation_trace_and_reopen() {
    let n = DIR.fetch_add(1, Ordering::Relaxed);
    let home = std::env::temp_dir().join(format!("opdb-review-079-{}-{n}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let pages = home.join("pages");
    let manifest = home.join("manifest");
    let mut store = RootPublisher::create(&pages, &manifest).unwrap();
    let mut model = BTreeMap::<Vec<u8>, Vec<u8>>::new();
    let mut seed = 0xD52F_A940_4DA1_7B83u64;

    for generation in 1..=73u64 {
        seed ^= seed << 7;
        seed ^= seed >> 9;
        seed ^= seed << 8;
        let key = vec![(seed & 7) as u8, ((seed >> 16) & 3) as u8];
        if generation % 6 == 0 {
            model.remove(&key);
        } else {
            model.insert(key, vec![(generation & 255) as u8, 0, (seed >> 32) as u8]);
        }
        let id = store.allocate_page_id().unwrap();
        let data = DiskPage {
            id,
            generation,
            entries: model.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            children: Vec::new(),
        };
        let persisted = store.publish(&[data], id).unwrap();
        assert_eq!(persisted.generation, generation);
        if generation % 7 == 0 || generation == 73 {
            drop(store);
            store = RootPublisher::open(&pages, &manifest).unwrap();
            let root = store.root().unwrap();
            assert_eq!(root.generation, generation);
            let actual: BTreeMap<Vec<u8>, Vec<u8>> =
                store.read_page(root.root_id).unwrap().entries.into_iter().collect();
            assert_eq!(actual, model, "generation {generation}");
        }
    }
    drop(store);
    fs::remove_dir_all(&home).unwrap();
}

#[test]
fn independent_failed_temp_write_restarts_from_previous_generation() {
    let n = DIR.fetch_add(1, Ordering::Relaxed);
    let home = std::env::temp_dir().join(format!("opdb-review-retry-079-{}-{n}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let pages = home.join("pages");
    let manifest = home.join("manifest");
    let mut store = RootPublisher::create(&pages, &manifest).unwrap();
    let old_id = store.allocate_page_id().unwrap();
    let old = DiskPage {
        id: old_id, generation: 1,
        entries: vec![(vec![0], vec![1])], children: vec![],
    };
    store.publish(&[old], old_id).unwrap();

    let orphan_id = store.allocate_page_id().unwrap();
    let orphan = DiskPage {
        id: orphan_id, generation: 2,
        entries: vec![(vec![0], vec![2])], children: vec![],
    };
    let failed = store.publish_with_hook(&[orphan], orphan_id, |step| {
        if step == CommitBoundary::TempWritten {
            Err(io::Error::other("independent injected fault"))
        } else { Ok(()) }
    });
    assert!(failed.is_err());
    drop(store);

    let mut recovered = RootPublisher::open(&pages, &manifest).unwrap();
    assert_eq!(recovered.root().unwrap().generation, 1);
    let new_id = recovered.allocate_page_id().unwrap();
    assert!(new_id > orphan_id, "orphan page identifiers must not be reused");
    let new = DiskPage {
        id: new_id, generation: 2,
        entries: vec![(vec![0], vec![9])], children: vec![],
    };
    recovered.publish(&[new], new_id).unwrap();
    drop(recovered);

    let mut done = RootPublisher::open(&pages, &manifest).unwrap();
    let root = done.root().unwrap();
    assert_eq!(root.generation, 2);
    assert_eq!(
        done.read_page(root.root_id).unwrap().entries,
        vec![(vec![0], vec![9])]
    );
    drop(done);
    fs::remove_dir_all(&home).unwrap();
}
