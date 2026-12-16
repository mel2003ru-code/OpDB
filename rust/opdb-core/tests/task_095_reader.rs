#![cfg(unix)]
use opdb_core::btree_disk::*;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Barrier;
use std::time::{Duration, Instant};

fn assert_send_sync<T: Send + Sync>() {}

fn sample_page(id: u64, generation: u64) -> DiskPage {
    DiskPage {
        id,
        generation: generation + 1,
        entries: vec![(vec![1], vec![2])],
        children: vec![],
    }
}

fn make_path(seed: u64) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("opdb-view-{}-{}", std::process::id(), seed))
}

fn check_seed(seed: u64) {
    assert_send_sync::<PageReader>();
    let count = seed;
    let path = make_path(seed);
    let _ = std::fs::remove_file(&path);

    let mut store = PageStore::create(&path).expect("create store");
    let mut expected: BTreeMap<u64, DiskPage> = BTreeMap::new();

    for i in 0..count {
        let id = store.allocate_page_id().expect("allocate id");
        let page = sample_page(id, i);
        store.append_page(&page).expect("append page");
        expected.insert(id, page);
    }
    store.sync().expect("sync initial");

    assert!(store.reader_snapshot(0).is_err());
    let insufficient_nonzero_budget = (count as usize - 1) * std::mem::size_of::<(u64, u64)>();
    assert!(insufficient_nonzero_budget > 0);
    assert!(store.reader_snapshot(insufficient_nonzero_budget).is_err());

    let budget = 1_000_000usize;
    let old_view = store.reader_snapshot(budget).expect("old snapshot");
    assert!(old_view.index_bytes() > 0);
    assert!(old_view.index_bytes() <= budget);

    let oracle = &expected;
    let appended = AtomicBool::new(false);
    let synced = AtomicBool::new(false);
    let finished = AtomicBool::new(false);
    let before_sync: [AtomicUsize; 4] = std::array::from_fn(|_| AtomicUsize::new(0));
    let after_sync: [AtomicUsize; 4] = std::array::from_fn(|_| AtomicUsize::new(0));
    let checked_reads = AtomicUsize::new(0);
    let start = Barrier::new(5);
    let (new_id, new_page) = std::thread::scope(|scope| {
        for worker in 0..4 {
            let reader = old_view.clone();
            let oracle_ref = oracle;
            let start_ref = &start;
            let appended_ref = &appended;
            let synced_ref = &synced;
            let finished_ref = &finished;
            let before_ref = &before_sync[worker];
            let after_ref = &after_sync[worker];
            let checked_ref = &checked_reads;
            scope.spawn(move || {
                start_ref.wait();
                while !finished_ref.load(Ordering::Acquire) {
                    for (id, page) in oracle_ref {
                        let got = reader.read_page(*id).expect("thread read");
                        assert_eq!(&got, page);
                        checked_ref.fetch_add(1, Ordering::Relaxed);
                    }
                    if appended_ref.load(Ordering::Acquire)
                        && !synced_ref.load(Ordering::Acquire)
                    {
                        before_ref.fetch_add(1, Ordering::Release);
                    }
                    if synced_ref.load(Ordering::Acquire) {
                        after_ref.fetch_add(1, Ordering::Release);
                    }
                    std::thread::yield_now();
                }
            });
        }

        start.wait();
        let id = store.allocate_page_id().expect("allocate new id");
        let page = sample_page(id, seed + 100);
        store.append_page(&page).expect("append new page");
        appended.store(true, Ordering::Release);
        for reads in &before_sync {
            let deadline = Instant::now() + Duration::from_secs(10);
            while reads.load(Ordering::Acquire) == 0 {
                if Instant::now() >= deadline {
                    finished.store(true, Ordering::Release);
                    panic!("cloned reader did not read between append and sync");
                }
                std::thread::yield_now();
            }
        }
        store.sync().expect("sync new page");
        synced.store(true, Ordering::Release);
        for reads in &after_sync {
            let deadline = Instant::now() + Duration::from_secs(10);
            while reads.load(Ordering::Acquire) == 0 {
                if Instant::now() >= deadline {
                    finished.store(true, Ordering::Release);
                    panic!("cloned reader did not read after sync");
                }
                std::thread::yield_now();
            }
        }
        finished.store(true, Ordering::Release);
        (id, page)
    });
    println!("seed={seed} concurrent_checked_reads={}", checked_reads.load(Ordering::Acquire));

    let mut new_expected = expected.clone();
    new_expected.insert(new_id, new_page.clone());

    assert!(matches!(
        old_view.read_page(new_id),
        Err(PageStoreError::UnknownPageId(id)) if id == new_id
    ));

    let new_view = store.reader_snapshot(budget).expect("new snapshot");
    for (id, page) in &new_expected {
        let got = new_view.read_page(*id).expect("new view read");
        assert_eq!(&got, page);
    }
    assert_eq!(
        &new_view.read_page(new_id).expect("new page read"),
        &new_page
    );

    let last_reader = old_view.clone();
    drop(old_view);
    drop(new_view);
    drop(store);

    assert!(matches!(
        PageStore::open(&path),
        Err(PageStoreError::Busy)
    ));

    for (id, page) in &expected {
        let got = last_reader.read_page(*id).expect("last reader old page");
        assert_eq!(&got, page);
    }
    drop(last_reader);

    let reopened = PageStore::open(&path).expect("reopen");
    let reopened_reader = reopened
        .reader_snapshot(budget)
        .expect("reopened snapshot");

    for (id, page) in &new_expected {
        let got = reopened_reader.read_page(*id).expect("reopened read");
        assert_eq!(&got, page);
    }

    let first_id = *expected.keys().next().expect("first id");
    let _ = reopened_reader.read_page(first_id).expect("warm read");

    let mut handle = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .expect("open for corruption");
    std::io::Seek::seek(&mut handle, std::io::SeekFrom::Start(100)).expect("seek byte");
    let mut byte = [0u8; 1];
    std::io::Read::read_exact(&mut handle, &mut byte).expect("read byte");
    std::io::Seek::seek(&mut handle, std::io::SeekFrom::Start(100)).expect("seek back");
    byte[0] ^= 0xff;
    std::io::Write::write_all(&mut handle, &byte).expect("write byte");
    handle.sync_all().expect("sync corrupt");
    drop(handle);

    assert!(reopened_reader.read_page(first_id).is_err());

    drop(reopened_reader);
    drop(reopened);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn reader_snapshot_seed_5() {
    check_seed(5);
}

#[test]
fn reader_snapshot_seed_9() {
    check_seed(9);
}
