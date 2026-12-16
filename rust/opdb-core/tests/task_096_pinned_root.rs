#![cfg(unix)]
use opdb_core::btree_disk::DiskPage;
use opdb_core::btree_manifest::*;
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn pinned_roots_survive_failed_publish_and_writer_drop() {
    for seed in [11u8, 29u8] {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("opdb-096-{}-{seed}-{nonce}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let pages = dir.join("pages.bin");
        let manifest = dir.join("manifest.bin");
        let mut writer = RootPublisher::create(&pages, &manifest).unwrap();
        assert!(matches!(writer.snapshot(4096), Err(ManifestError::Malformed)));
        let mut oracle = BTreeMap::new();
        let first = writer.allocate_page_id().unwrap();
        let p1 = DiskPage { id: first, generation: 1, entries: vec![(vec![seed], vec![1])], children: vec![] };
        let root1 = writer.publish(&[p1.clone()], first).unwrap();
        oracle.insert(first, p1);
        let v1 = writer.snapshot(4096).unwrap();
        let last = writer.allocate_page_id().unwrap();
        let p2 = DiskPage { id: last, generation: 2, entries: vec![(vec![seed], vec![2])], children: vec![] };
        let root2 = writer.publish(&[p2.clone()], last).unwrap();
        oracle.insert(last, p2);
        let v2 = writer.snapshot(4096).unwrap();
        assert_eq!(root1.generation, 1);
        assert_eq!(root2.generation, 2);
        assert_eq!(v1.root(), root1);
        assert_eq!(v2.root(), root2);
        assert!(v1.read_page(last).is_err());
        assert!(writer.snapshot(0).is_err());
        for (id, expected) in &oracle { assert_eq!(&v2.read_page(*id).unwrap(), expected); }
        let failed_id = writer.allocate_page_id().unwrap();
        let p3 = DiskPage { id: failed_id, generation: 3, entries: vec![(vec![seed], vec![3])], children: vec![] };
        let failed = writer.publish_with_hook(&[p3], failed_id, |step| {
            if step == CommitBoundary::TempSynced { Err(std::io::Error::other("injected")) } else { Ok(()) }
        });
        assert!(failed.is_err());
        assert!(matches!(writer.snapshot(4096), Err(ManifestError::Failed)));
        assert_eq!(&v1.read_page(first).unwrap(), oracle.get(&first).unwrap());
        assert!(v2.read_page(failed_id).is_err());
        let final_view = v2.clone();
        drop(writer);
        drop(v1);
        drop(v2);
        assert!(matches!(RootPublisher::open(&pages, &manifest), Err(ManifestError::Busy)));
        assert_eq!(&final_view.read_page(last).unwrap(), oracle.get(&last).unwrap());
        drop(final_view);
        let reopened = RootPublisher::open(&pages, &manifest).unwrap();
        let restored = reopened.snapshot(4096).unwrap();
        assert_eq!(restored.root(), root2);
        for (id, expected) in &oracle { assert_eq!(&restored.read_page(*id).unwrap(), expected); }
        drop(restored);
        drop(reopened);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
