use opdb_core::btree_disk::DiskPage;
use opdb_core::btree_manifest::{self, CommitBoundary, ManifestError, RootPublisher};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io;
use std::path::Path;

const TEST_SEED: u8 = 42;

#[test]
fn pinned_roots_survive_failed_publish_and_writer_drop() {
    let dir = env::temp_dir().join(format!("opdb-105-{}-{}", std::process::id(), TEST_SEED));
    fs::create_dir_all(&dir).unwrap();
    let pages_path = dir.join("pages.bin");
    let manifest_path = dir.join("manifest.bin");

    // --- Setup: baseline database ---
    let mut writer = RootPublisher::create(&pages_path, &manifest_path).unwrap();
    assert!(matches!(writer.snapshot(4096), Err(ManifestError::Malformed)));

    let mut oracle = BTreeMap::new();
    let first = writer.allocate_page_id().unwrap();
    let p1 = DiskPage { id: first, generation: 1, entries: vec![(vec![TEST_SEED], vec![1])], children: vec![] };
    let root1 = writer.publish(&[p1.clone()], first).unwrap();
    oracle.insert(first, p1);
    let v1 = writer.snapshot(4096).unwrap();
    assert_eq!(root1.generation, 1);
    assert_eq!(v1.root(), root1);

    let last_before = *oracle.keys().last().unwrap_or(&first);
    let last_id = writer.allocate_page_id().unwrap();
    let p2 = DiskPage { id: last_id, generation: 2, entries: vec![(vec![TEST_SEED], vec![2])], children: vec![] };
    let root2 = writer.publish(&[p2.clone()], last_id).unwrap();
    oracle.insert(last_id, p2);
    let v2 = writer.snapshot(4096).unwrap();
    assert_eq!(root2.generation, 2);
    assert_eq!(v2.root(), root2);

    // --- Verify pinned snapshots before failure ---
    assert!(v1.read_page(last_id).is_err());
    assert!(writer.snapshot(0).is_err());
    for (id, expected) in &oracle {
        assert_eq!(&v2.read_page(*id).unwrap(), expected);
    }

    // --- Inject I/O failure during publication ---
    let failed_id = writer.allocate_page_id().unwrap();
    let p3 = DiskPage { id: failed_id, generation: 3, entries: vec![(vec![TEST_SEED], vec![3])], children: vec![] };
    let failed = writer.publish_with_hook(&[p3], failed_id, |step| {
        if step == CommitBoundary::TempSynced {
            Err(io::Error::other("injected I/O failure"))
        } else {
            Ok(())
        }
    });
    assert!(failed.is_err());
    assert!(matches!(writer.snapshot(4096), Err(ManifestError::Failed)));
    assert!(v2.read_page(failed_id).is_err());

    // --- Baseline pinned snapshots survive ---
    assert_eq!(&v1.read_page(first).unwrap(), oracle.get(&first).unwrap());
    let final_view = v2.clone();
    drop(writer);
    drop(v1);
    drop(v2);

    // --- Reopen observes the manifest that was actually renamed ---
    assert!(matches!(RootPublisher::open(&pages_path, &manifest_path), Err(ManifestError::Busy)));
    assert_eq!(&final_view.read_page(last_id).unwrap(), oracle.get(&last_id).unwrap());
    drop(final_view);

    let reopened = RootPublisher::open(&pages_path, &manifest_path).unwrap();
    let restored = reopened.snapshot(4096).unwrap();
    assert_eq!(restored.root(), root2);
    for (id, expected) in &oracle {
        assert_eq!(&restored.read_page(*id).unwrap(), expected);
    }
    drop(restored);
    drop(reopened);

    // --- Cleanup ---
    fs::remove_dir_all(&dir).unwrap();
}
