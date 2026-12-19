//! TASK-121: repeated publication failures and reopens on one persistent
//! B-tree, driven only through the public `batch_with_hook` and commit
//! boundaries. After every failure the database is reopened and the visible
//! generation plus contents are compared with an independent `BTreeMap`
//! oracle that applies the manifest rename boundary.
//!
//! This is fault injection at named syscall boundaries, not a power-loss
//! claim: the hook runs after the boundary, and the process never crashes.
//!
//! Ownership note: `PersistentBTree` owns the page-file and manifest locks
//! for its whole lifetime, so every live handle is dropped before the same
//! directory is reopened. Reopening while a handle is alive fails closed with
//! `Storage(Busy)`.

use opdb_core::btree_manifest::CommitBoundary;
use opdb_core::btree_persistent::{Mutation, PersistentBTree, PersistentError};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static DIR_NONCE: AtomicU64 = AtomicU64::new(0);

/// Bounded temporary directory removed on drop.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let base = std::env::temp_dir();
        for _ in 0..64 {
            let nonce = DIR_NONCE.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!(
                "opdb-task121-{}-{}-{}",
                label,
                std::process::id(),
                nonce
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self { path },
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("cannot create temporary directory: {error}"),
            }
        }
        panic!("temporary directory names exhausted");
    }

    fn pages(&self) -> PathBuf {
        self.path.join("pages.opdb")
    }

    fn manifest(&self) -> PathBuf {
        self.path.join("root.manifest")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Independent oracle: a plain `BTreeMap` plus the generation that the
/// manifest rename boundary would have published.
struct Oracle {
    map: BTreeMap<Vec<u8>, Vec<u8>>,
    generation: u64,
}

impl Oracle {
    fn new() -> Self {
        Self { map: BTreeMap::new(), generation: 1 }
    }

    /// Apply one batch with exact sequential semantics (last mutation per key
    /// wins) and advance the generation, as a successful publication would.
    fn apply(&mut self, ops: &[Mutation]) {
        for op in ops {
            match op {
                Mutation::Put(key, value) => {
                    self.map.insert(key.clone(), value.clone());
                }
                Mutation::Delete(key) => {
                    self.map.remove(key);
                }
            }
        }
        self.generation += 1;
    }

    fn rows(&self) -> Vec<(Vec<u8>, Vec<u8>)> {
        self.map
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }
}

/// Reopen the database and assert that the visible generation and every
/// visible record match the oracle exactly. The reopened handle is dropped
/// before returning so the caller can reopen the same directory again.
fn assert_reopened_matches(pages: &Path, manifest: &Path, oracle: &Oracle, context: &str) {
    let mut reopened = PersistentBTree::open(pages, manifest)
        .unwrap_or_else(|error| panic!("{context}: reopen failed: {error:?}"));
    assert_eq!(
        reopened.generation(),
        oracle.generation,
        "{context}: visible generation must follow the manifest rename boundary"
    );
    let entries = reopened
        .entries()
        .unwrap_or_else(|error| panic!("{context}: entries failed: {error:?}"));
    assert_eq!(entries, oracle.rows(), "{context}: visible records must match the oracle");
    for (key, value) in oracle.map.iter() {
        assert_eq!(
            reopened.get(key).unwrap_or_else(|error| panic!("{context}: get failed: {error:?}")),
            Some(value.clone()),
            "{context}: point lookup must match the oracle"
        );
    }
    // A key that is never written must stay absent across every reopen.
    assert_eq!(
        reopened.get(b"task-121-absent-key").expect("get absent key"),
        None,
        "{context}: absent key must stay absent"
    );
    drop(reopened);
}

/// A boundary that fails the publication. `Renamed` and `DirectorySynced`
/// fail after the manifest rename, so the new generation is already visible.
fn failing_boundary(boundary: CommitBoundary) -> io::Result<()> {
    Err(io::Error::other(format!("injected failure at {boundary:?}")))
}

fn key(n: u32) -> Vec<u8> {
    format!("key-{n:04}").into_bytes()
}

fn value(n: u32, tag: &str) -> Vec<u8> {
    format!("value-{n:04}-{tag}").into_bytes()
}

/// Every boundary is exercised in order on the same persistent B-tree. Each
/// failure poisons the writer, is followed by a reopen, and is followed by a
/// successful write that must become visible to the next reopen.
#[test]
fn repeated_publication_failures_reopen_and_recover() {
    let dir = TempDir::new("repeated");
    let pages = dir.pages();
    let manifest = dir.manifest();

    let mut db = PersistentBTree::create(&pages, &manifest).expect("create database");
    let mut oracle = Oracle::new();
    assert_eq!(db.generation(), oracle.generation);

    // Previously acknowledged writes: a multi-key batch that succeeds.
    let acknowledged = vec![
        Mutation::Put(key(1), value(1, "ack")),
        Mutation::Put(key(2), value(2, "ack")),
        Mutation::Put(key(3), value(3, "ack")),
    ];
    db.batch(&acknowledged).expect("acknowledged batch");
    oracle.apply(&acknowledged);
    // Release the writer lock before reopening the same directory.
    drop(db);
    assert_reopened_matches(&pages, &manifest, &oracle, "after acknowledged batch");

    let boundaries = [
        CommitBoundary::PagesWritten,
        CommitBoundary::DataSynced,
        CommitBoundary::TempWritten,
        CommitBoundary::TempSynced,
        CommitBoundary::Renamed,
        CommitBoundary::DirectorySynced,
    ];

    for (cycle, boundary) in boundaries.into_iter().enumerate() {
        let context = format!("cycle {cycle} at {boundary:?}");

        // Reopen before each cycle so the writer is healthy again.
        let mut db = PersistentBTree::open(&pages, &manifest)
            .unwrap_or_else(|error| panic!("{context}: reopen before cycle failed: {error:?}"));
        assert_eq!(db.generation(), oracle.generation, "{context}: generation before cycle");

        // Replacement of an acknowledged key plus a fresh insert.
        let failing = vec![
            Mutation::Put(key(2), value(2, "replaced")),
            Mutation::Put(key(10 + cycle as u32), value(10 + cycle as u32, "new")),
        ];
        let result = db.batch_with_hook(&failing, |seen| {
            if seen == boundary {
                failing_boundary(seen)
            } else {
                Ok(())
            }
        });
        assert!(
            matches!(result, Err(PersistentError::Storage(_))),
            "{context}: publication must fail at the injected boundary, got {result:?}"
        );

        // Fail-closed writer behavior: the failed handle must refuse further
        // writes and must not change the visible generation.
        let generation_after_failure = db.generation();
        let refused = db.batch(&[Mutation::Put(key(99), value(99, "refused"))]);
        assert!(
            matches!(refused, Err(PersistentError::Poisoned)),
            "{context}: poisoned writer must refuse writes, got {refused:?}"
        );
        assert_eq!(
            db.generation(),
            generation_after_failure,
            "{context}: refused write must not change the generation"
        );
        // Release the poisoned handle's locks before reopening.
        drop(db);

        // The manifest rename boundary decides what a reopen can see.
        let renamed = matches!(
            boundary,
            CommitBoundary::Renamed | CommitBoundary::DirectorySynced
        );
        if renamed {
            oracle.apply(&failing);
        }
        assert_reopened_matches(&pages, &manifest, &oracle, &context);

        // Subsequent successful write on a fresh handle, including a deletion
        // of a previously acknowledged key.
        let mut db = PersistentBTree::open(&pages, &manifest)
            .unwrap_or_else(|error| panic!("{context}: reopen after failure failed: {error:?}"));
        let recovery = vec![
            Mutation::Put(key(20 + cycle as u32), value(20 + cycle as u32, "recovered")),
            Mutation::Delete(key(1)),
        ];
        db.batch(&recovery)
            .unwrap_or_else(|error| panic!("{context}: recovery batch failed: {error:?}"));
        oracle.apply(&recovery);
        drop(db);
        assert_reopened_matches(&pages, &manifest, &oracle, &context);
    }

    // Final reopen: the oracle still describes the visible database.
    assert_reopened_matches(&pages, &manifest, &oracle, "final reopen");
}

/// A single key is replaced and deleted across repeated failures, so the
/// oracle checks replacement and deletion semantics rather than only inserts.
#[test]
fn replacement_and_deletion_survive_repeated_failures() {
    let dir = TempDir::new("replace-delete");
    let pages = dir.pages();
    let manifest = dir.manifest();

    let mut db = PersistentBTree::create(&pages, &manifest).expect("create database");
    let mut oracle = Oracle::new();

    let seed = vec![
        Mutation::Put(key(1), value(1, "seed")),
        Mutation::Put(key(2), value(2, "seed")),
    ];
    db.batch(&seed).expect("seed batch");
    oracle.apply(&seed);

    // Replacement fails before the rename: the old value stays visible.
    let replacement = vec![Mutation::Put(key(1), value(1, "replacement"))];
    let result = db.batch_with_hook(&replacement, |seen| {
        if seen == CommitBoundary::TempSynced {
            failing_boundary(seen)
        } else {
            Ok(())
        }
    });
    assert!(matches!(result, Err(PersistentError::Storage(_))));
    drop(db);
    assert_reopened_matches(&pages, &manifest, &oracle, "replacement before rename");

    // Replacement fails after the rename: the new value is visible.
    let mut db = PersistentBTree::open(&pages, &manifest).expect("reopen");
    let result = db.batch_with_hook(&replacement, |seen| {
        if seen == CommitBoundary::Renamed {
            failing_boundary(seen)
        } else {
            Ok(())
        }
    });
    assert!(matches!(result, Err(PersistentError::Storage(_))));
    oracle.apply(&replacement);
    drop(db);
    assert_reopened_matches(&pages, &manifest, &oracle, "replacement after rename");

    // Deletion fails before the rename: the key stays visible.
    let mut db = PersistentBTree::open(&pages, &manifest).expect("reopen");
    let deletion = vec![Mutation::Delete(key(2))];
    let result = db.batch_with_hook(&deletion, |seen| {
        if seen == CommitBoundary::DataSynced {
            failing_boundary(seen)
        } else {
            Ok(())
        }
    });
    assert!(matches!(result, Err(PersistentError::Storage(_))));
    drop(db);
    assert_reopened_matches(&pages, &manifest, &oracle, "deletion before rename");

    // Deletion fails after the rename: the key is gone.
    let mut db = PersistentBTree::open(&pages, &manifest).expect("reopen");
    let result = db.batch_with_hook(&deletion, |seen| {
        if seen == CommitBoundary::DirectorySynced {
            failing_boundary(seen)
        } else {
            Ok(())
        }
    });
    assert!(matches!(result, Err(PersistentError::Storage(_))));
    oracle.apply(&deletion);
    drop(db);
    assert_reopened_matches(&pages, &manifest, &oracle, "deletion after rename");

    // A later successful write still works on the same persistent files.
    let mut db = PersistentBTree::open(&pages, &manifest).expect("reopen");
    let later = vec![Mutation::Put(key(3), value(3, "later"))];
    db.batch(&later).expect("later batch");
    oracle.apply(&later);
    drop(db);
    assert_reopened_matches(&pages, &manifest, &oracle, "after later write");
}
