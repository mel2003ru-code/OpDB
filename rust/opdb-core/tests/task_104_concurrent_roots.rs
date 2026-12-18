#![cfg(unix)]
use opdb_core::btree_disk::DiskPage;
use opdb_core::btree_manifest::{ManifestError, RootPublisher};
use std::collections::BTreeMap;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[test]
fn concurrent_pinned_roots_keep_their_generation() {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("opdb-104-{}-{nonce}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let pages = dir.join("pages.bin");
    let manifest = dir.join("manifest.bin");
    let mut writer = RootPublisher::create(&pages, &manifest).unwrap();
    let mut oracle = BTreeMap::new();
    let mut readers = Vec::new();
    let timeout = Duration::from_secs(30);

    for generation in 1..=3 {
        let id = writer.allocate_page_id().unwrap();
        let page = DiskPage {
            id,
            generation,
            entries: vec![(vec![generation as u8], vec![generation as u8 + 10])],
            children: vec![],
        };
        let root = writer.publish(&[page.clone()], id).unwrap();
        oracle.insert(id, page);
        let original_view = writer.snapshot(4096).unwrap();
        let view = original_view.clone();
        drop(original_view);
        let expected = oracle.clone();
        let (commands, receive) = channel::<Option<u64>>();
        let (results, result) = channel();
        let handle = thread::spawn(move || {
            loop {
                match receive.recv_timeout(timeout) {
                    Ok(Some(future_id)) => {
                        assert_eq!(view.root(), root);
                        assert!(view.read_page(future_id).is_err());
                        let mut count = 0;
                        for _ in 0..100 {
                            for (id, page) in &expected {
                                assert_eq!(&view.read_page(*id).unwrap(), page);
                                count += 1;
                            }
                        }
                        results.send(count).unwrap();
                    }
                    Ok(None) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => panic!("reader command timed out"),
                }
            }
        });
        readers.push((commands, result, handle));
    }

    let next = writer.allocate_page_id().unwrap();
    for (commands, _, _) in &readers {
        commands.send(Some(next)).unwrap();
    }
    let final_page = DiskPage {
        id: next,
        generation: 4,
        entries: vec![(b"four".to_vec(), b"value".to_vec())],
        children: vec![],
    };
    let final_root = writer.publish(&[final_page.clone()], next).unwrap();
    oracle.insert(next, final_page);
    for (i, (_, results, _)) in readers.iter().enumerate() {
        assert_eq!(results.recv_timeout(timeout).unwrap(), (i + 1) * 100);
    }
    let held = writer.snapshot(4096).unwrap();
    let last_clone = held.clone();
    drop(held);
    drop(writer);
    assert!(matches!(RootPublisher::open(&pages, &manifest), Err(ManifestError::Busy)));
    for (commands, _, _) in &readers {
        commands.send(Some(0)).unwrap();
    }
    for (i, (_, results, _)) in readers.iter().enumerate() {
        assert_eq!(results.recv_timeout(timeout).unwrap(), (i + 1) * 100);
    }
    for (commands, _, _) in &readers {
        commands.send(None).unwrap();
    }
    for (_, _, handle) in readers {
        handle.join().unwrap();
    }
    assert!(matches!(RootPublisher::open(&pages, &manifest), Err(ManifestError::Busy)));
    assert_eq!(last_clone.root(), final_root);
    drop(last_clone);
    let reopened = RootPublisher::open(&pages, &manifest).unwrap();
    let view = reopened.snapshot(4096).unwrap();
    assert_eq!(view.root(), final_root);
    for (id, page) in oracle {
        assert_eq!(view.read_page(id).unwrap(), page);
    }
    drop(view);
    drop(reopened);
    std::fs::remove_dir_all(dir).unwrap();
}
