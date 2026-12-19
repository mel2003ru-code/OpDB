//! TASK-124: M6 B-tree batch validation and duplicate keys.
//!
//! Mixed batches with repeated puts and deletes on the same binary keys are
//! compared against an independent `BTreeMap` oracle. An empty batch must not
//! publish a generation, and a batch containing an oversized record must fail
//! before changing durable bytes or the visible generation, even when valid
//! operations precede it. Reopen and verify subsequent writes.

use opdb_core::btree_persistent::{Mutation, PersistentBTree, PersistentError};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_NONCE: AtomicU64 = AtomicU64::new(0);

/// Minimal temporary directory helper built only on `std`.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let base = std::env::temp_dir();
        for _ in 0..64 {
            let nonce = TEMP_NONCE.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!(
                "opdb-task-124-{}-{}-{}",
                label,
                std::process::id(),
                nonce
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self { path },
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("failed to create temp dir {}: {error}", path.display()),
            }
        }
        panic!("exhausted temp dir names for {label}");
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn page_path(dir: &TempDir) -> PathBuf {
    dir.path().join("pages.bin")
}

fn manifest_path(dir: &TempDir) -> PathBuf {
    dir.path().join("root.manifest")
}

fn open_db(dir: &TempDir) -> PersistentBTree {
    PersistentBTree::open(page_path(dir), manifest_path(dir)).expect("open persistent btree")
}

/// Independent oracle: apply the same sequential mutations to a `BTreeMap`.
fn apply_oracle(oracle: &mut BTreeMap<Vec<u8>, Vec<u8>>, ops: &[Mutation]) {
    for op in ops {
        match op {
            Mutation::Put(key, value) => {
                oracle.insert(key.clone(), value.clone());
            }
            Mutation::Delete(key) => {
                oracle.remove(key);
            }
        }
    }
}

fn oracle_rows(oracle: &BTreeMap<Vec<u8>, Vec<u8>>) -> Vec<(Vec<u8>, Vec<u8>)> {
    oracle
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

fn assert_matches_oracle(db: &mut PersistentBTree, oracle: &BTreeMap<Vec<u8>, Vec<u8>>, context: &str) {
    let expected = oracle_rows(oracle);
    let actual = db.entries().expect("read entries");
    assert_eq!(actual, expected, "{context}: entries differ from oracle");
    assert_eq!(actual.len(), oracle.len(), "{context}: row count differs from oracle");
    for (key, value) in oracle {
        assert_eq!(
            db.get(key).expect("get key"),
            Some(value.clone()),
            "{context}: get({key:?}) differs from oracle"
        );
    }
}

/// Binary keys that exercise ordering beyond ASCII and include shared prefixes.
fn binary_key(seed: u8) -> Vec<u8> {
    vec![0x00, seed, 0xff, seed.wrapping_mul(7), 0x80]
}

fn binary_value(seed: u8, len: usize) -> Vec<u8> {
    (0..len).map(|i| seed.wrapping_add(i as u8)).collect()
}

#[test]
fn mixed_batch_with_repeated_puts_and_deletes_matches_btreemap_oracle() {
    let dir = TempDir::new("mixed");
    let mut db = PersistentBTree::create(page_path(&dir), manifest_path(&dir)).expect("create");
    let mut oracle = BTreeMap::new();

    assert_eq!(db.generation(), 1, "fresh database starts at generation 1");
    assert_matches_oracle(&mut db, &oracle, "after create");

    // Seed some keys so later deletes and overwrites act on existing rows.
    let seed_ops = vec![
        Mutation::Put(binary_key(1), binary_value(1, 8)),
        Mutation::Put(binary_key(2), binary_value(2, 8)),
        Mutation::Put(binary_key(3), binary_value(3, 8)),
        Mutation::Put(binary_key(4), binary_value(4, 8)),
    ];
    let rows = db.batch(&seed_ops).expect("seed batch");
    apply_oracle(&mut oracle, &seed_ops);
    assert_eq!(rows, oracle.len(), "seed batch row count");
    assert_eq!(db.generation(), 2, "seed batch publishes one generation");
    assert_matches_oracle(&mut db, &oracle, "after seed batch");

    // One batch mixing inserts, overwrites, deletes of existing keys, deletes of
    // absent keys, and repeated mutations of the same key in non-sorted order.
    // The last mutation for a key must win, exactly as sequential application.
    let mixed_ops = vec![
        Mutation::Put(binary_key(9), binary_value(9, 12)),
        Mutation::Delete(binary_key(2)),
        Mutation::Put(binary_key(1), binary_value(11, 20)),
        Mutation::Put(binary_key(5), binary_value(5, 4)),
        Mutation::Delete(binary_key(5)),
        Mutation::Put(binary_key(5), binary_value(55, 6)),
        Mutation::Delete(binary_key(3)),
        Mutation::Delete(binary_key(3)),
        Mutation::Put(binary_key(3), binary_value(33, 10)),
        Mutation::Delete(binary_key(3)),
        Mutation::Put(binary_key(7), binary_value(7, 16)),
        Mutation::Put(binary_key(7), binary_value(77, 3)),
        Mutation::Delete(binary_key(7)),
        Mutation::Put(binary_key(7), binary_value(177, 9)),
        Mutation::Delete(binary_key(200)),
        Mutation::Put(binary_key(4), binary_value(44, 5)),
        Mutation::Put(binary_key(4), binary_value(144, 7)),
        Mutation::Delete(binary_key(1)),
        Mutation::Put(binary_key(1), binary_value(111, 11)),
        Mutation::Put(binary_key(0), binary_value(0, 1)),
        Mutation::Delete(binary_key(0)),
    ];

    let generation_before = db.generation();
    let rows = db.batch(&mixed_ops).expect("mixed batch");
    apply_oracle(&mut oracle, &mixed_ops);
    assert_eq!(rows, oracle.len(), "mixed batch row count");
    assert_eq!(
        db.generation(),
        generation_before + 1,
        "mixed batch publishes exactly one generation"
    );
    assert_matches_oracle(&mut db, &oracle, "after mixed batch");

    // A second mixed batch that deletes everything it inserts and re-inserts
    // keys deleted earlier in the same batch.
    let second_ops = vec![
        Mutation::Delete(binary_key(9)),
        Mutation::Put(binary_key(9), binary_value(99, 2)),
        Mutation::Delete(binary_key(9)),
        Mutation::Put(binary_key(2), binary_value(22, 3)),
        Mutation::Delete(binary_key(2)),
        Mutation::Put(binary_key(2), binary_value(222, 4)),
        Mutation::Put(binary_key(6), binary_value(6, 6)),
        Mutation::Delete(binary_key(6)),
        Mutation::Put(binary_key(8), binary_value(8, 8)),
        Mutation::Put(binary_key(8), binary_value(88, 8)),
    ];
    let generation_before = db.generation();
    let rows = db.batch(&second_ops).expect("second mixed batch");
    apply_oracle(&mut oracle, &second_ops);
    assert_eq!(rows, oracle.len(), "second mixed batch row count");
    assert_eq!(db.generation(), generation_before + 1, "second batch generation");
    assert_matches_oracle(&mut db, &oracle, "after second mixed batch");

    // Reopen and confirm the committed state is durable and matches the oracle.
    drop(db);
    let mut reopened = open_db(&dir);
    assert_matches_oracle(&mut reopened, &oracle, "after reopen");

    // Subsequent writes after reopen must still be correct.
    let follow_up = vec![
        Mutation::Put(binary_key(10), binary_value(10, 10)),
        Mutation::Delete(binary_key(4)),
        Mutation::Put(binary_key(4), binary_value(104, 12)),
        Mutation::Delete(binary_key(10)),
    ];
    let generation_before = reopened.generation();
    let rows = reopened.batch(&follow_up).expect("follow-up batch after reopen");
    apply_oracle(&mut oracle, &follow_up);
    assert_eq!(rows, oracle.len(), "follow-up row count");
    assert_eq!(reopened.generation(), generation_before + 1, "follow-up generation");
    assert_matches_oracle(&mut reopened, &oracle, "after follow-up batch");

    drop(reopened);
    let mut reopened_again = open_db(&dir);
    assert_matches_oracle(&mut reopened_again, &oracle, "after second reopen");
}

#[test]
fn empty_batch_does_not_publish_a_generation() {
    let dir = TempDir::new("empty");
    let mut db = PersistentBTree::create(page_path(&dir), manifest_path(&dir)).expect("create");
    let mut oracle = BTreeMap::new();

    let generation = db.generation();
    let rows = db.batch(&[]).expect("empty batch");
    assert_eq!(rows, 0, "empty batch reports committed row count");
    assert_eq!(db.generation(), generation, "empty batch must not publish a generation");
    assert_matches_oracle(&mut db, &oracle, "after empty batch on empty db");

    // Populate, then confirm an empty batch still leaves generation and rows alone.
    let ops = vec![
        Mutation::Put(binary_key(1), binary_value(1, 4)),
        Mutation::Put(binary_key(2), binary_value(2, 4)),
    ];
    let rows = db.batch(&ops).expect("populate");
    apply_oracle(&mut oracle, &ops);
    assert_eq!(rows, oracle.len());
    let generation = db.generation();

    let rows = db.batch(&[]).expect("empty batch after populate");
    assert_eq!(rows, oracle.len(), "empty batch reports existing row count");
    assert_eq!(db.generation(), generation, "empty batch must not publish a generation");
    assert_matches_oracle(&mut db, &oracle, "after empty batch on populated db");

    drop(db);
    let mut reopened = open_db(&dir);
    assert_eq!(reopened.generation(), generation, "reopen sees unchanged generation");
    assert_matches_oracle(&mut reopened, &oracle, "after reopen following empty batches");
}

#[test]
fn oversized_record_fails_before_durable_or_visible_changes() {
    let dir = TempDir::new("oversized");
    let mut db = PersistentBTree::create(page_path(&dir), manifest_path(&dir)).expect("create");
    let mut oracle = BTreeMap::new();

    // Establish a committed baseline.
    let baseline_ops = vec![
        Mutation::Put(binary_key(1), binary_value(1, 8)),
        Mutation::Put(binary_key(2), binary_value(2, 8)),
    ];
    db.batch(&baseline_ops).expect("baseline batch");
    apply_oracle(&mut oracle, &baseline_ops);
    assert_matches_oracle(&mut db, &oracle, "after baseline");

    let generation_before = db.generation();
    let pages_before = fs::read(page_path(&dir)).expect("read page file before");
    let manifest_before = fs::read(manifest_path(&dir)).expect("read manifest before");

    // A single record whose key and value cannot fit in a 4096-byte page.
    let oversized = Mutation::Put(binary_key(9), vec![0xAB; 8192]);

    // Valid operations precede the oversized record; none may be applied.
    let ops = vec![
        Mutation::Put(binary_key(3), binary_value(3, 8)),
        Mutation::Delete(binary_key(1)),
        Mutation::Put(binary_key(4), binary_value(4, 8)),
        oversized,
        Mutation::Put(binary_key(5), binary_value(5, 8)),
    ];

    let error = db.batch(&ops).expect_err("oversized batch must fail");
    assert!(
        matches!(error, PersistentError::RecordTooLarge),
        "expected RecordTooLarge, got {error:?}"
    );

    // Visible generation and contents are unchanged.
    assert_eq!(db.generation(), generation_before, "generation must not change on failure");
    assert_matches_oracle(&mut db, &oracle, "after oversized batch failure");

    // Durable bytes are unchanged.
    let pages_after = fs::read(page_path(&dir)).expect("read page file after");
    let manifest_after = fs::read(manifest_path(&dir)).expect("read manifest after");
    assert_eq!(pages_after, pages_before, "page file bytes must be unchanged");
    assert_eq!(manifest_after, manifest_before, "manifest bytes must be unchanged");

    // The handle must remain usable and subsequent valid writes must succeed.
    let follow_up = vec![
        Mutation::Put(binary_key(6), binary_value(6, 8)),
        Mutation::Delete(binary_key(2)),
    ];
    let rows = db.batch(&follow_up).expect("valid batch after failure");
    apply_oracle(&mut oracle, &follow_up);
    assert_eq!(rows, oracle.len(), "follow-up row count");
    assert_eq!(db.generation(), generation_before + 1, "follow-up generation");
    assert_matches_oracle(&mut db, &oracle, "after follow-up batch");

    // Reopen and verify the durable state reflects only the valid writes.
    drop(db);
    let mut reopened = open_db(&dir);
    assert_eq!(reopened.generation(), generation_before + 1, "reopen generation");
    assert_matches_oracle(&mut reopened, &oracle, "after reopen following failure");
}
