#![cfg(unix)]
use opdb_core::btree_disk::DiskPage;
use opdb_core::btree_manifest::{CommitBoundary, ManifestError, RootPublisher};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

const TEST_SEED: u8 = 42;

fn run_boundary_test(boundary: CommitBoundary, dir_name: &str) {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = env::temp_dir().join(format!("{}-{}-{nonce}", dir_name, std::process::id()));
    fs::create_dir(&dir).unwrap();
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
    let failed = writer.publish_with_hook(&[p3.clone()], failed_id, |step| {
        if step == boundary {
            Err(io::Error::other("injected I/O failure"))
        } else {
            Ok(())
        }
    });
    assert!(failed.is_err());
    assert!(matches!(writer.snapshot(4096), Err(ManifestError::Failed)));
    assert!(matches!(writer.allocate_page_id(), Err(ManifestError::Failed)));
    assert!(matches!(writer.publish(&[p3.clone()], failed_id), Err(ManifestError::Failed)));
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
    let renamed = matches!(boundary, CommitBoundary::Renamed | CommitBoundary::DirectorySynced);
    if renamed {
        assert_eq!(restored.root().generation, 3);
        assert_eq!(restored.root().root_id, failed_id);
        oracle.insert(failed_id, p3);
    } else {
        assert_eq!(restored.root(), root2);
        assert!(restored.read_page(failed_id).is_err());
    }
    for (id, expected) in &oracle {
        assert_eq!(&restored.read_page(*id).unwrap(), expected);
    }
    drop(restored);
    drop(reopened);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn pinned_roots_survive_failed_publish_and_writer_drop_pages_written() {
    run_boundary_test(CommitBoundary::PagesWritten, "opdb-105-pages-written");
}

#[test]
fn pinned_roots_survive_failed_publish_and_writer_drop_data_synced() {
    run_boundary_test(CommitBoundary::DataSynced, "opdb-105-data-synced");
}

#[test]
fn pinned_roots_survive_failed_publish_and_writer_drop_temp_written() {
    run_boundary_test(CommitBoundary::TempWritten, "opdb-105-temp-written");
}

#[test]
fn pinned_roots_survive_failed_publish_and_writer_drop_temp_synced() {
    run_boundary_test(CommitBoundary::TempSynced, "opdb-105-temp-synced");
}

#[test]
fn pinned_roots_survive_failed_publish_and_writer_drop_renamed() {
    run_boundary_test(CommitBoundary::Renamed, "opdb-105-renamed");
}

#[test]
fn pinned_roots_survive_failed_publish_and_writer_drop_directory_synced() {
    run_boundary_test(CommitBoundary::DirectorySynced, "opdb-105-directory-synced");
}
