//! TASK-119: deterministic mixed inserts, replacements and deletes of
//! variable-length binary keys and values across multiple B-tree levels and
//! page splits. An independent BTreeMap is the oracle; get, entries and
//! bounded ranges are compared after each phase and after repeated reopen.
//!
//! No engine changes: this test only uses the public persistent B-tree API.

use opdb_core::btree_persistent::{Mutation, PersistentBTree};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NONCE: AtomicU64 = AtomicU64::new(0);

/// Minimal temporary directory guard; removed on drop.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let nonce = NONCE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "opdb-task119-{}-{}-{}",
            label,
            std::process::id(),
            nonce
        ));
        fs::create_dir_all(&path).expect("create temporary directory");
        Self { path }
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

/// Deterministic xorshift64* generator; no external crates.
struct Rng {
    state: u64,
}

impl Rng {
    fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed },
        }
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, bound: usize) -> usize {
        assert!(bound > 0, "bound must be positive");
        (self.next_u64() % bound as u64) as usize
    }
}

/// Variable-length binary key. Lengths span 1..=48 bytes so that keys of
/// different sizes share prefixes and sort in non-obvious orders.
fn make_key(rng: &mut Rng, index: usize) -> Vec<u8> {
    let len = 1 + rng.below(48);
    let mut key = Vec::with_capacity(len);
    // A small alphabet plus occasional high bytes exercises binary ordering.
    for i in 0..len {
        let byte = match rng.below(8) {
            0 => 0x00,
            1 => 0xFF,
            2 => 0x80,
            _ => (rng.next_u64() & 0xFF) as u8,
        };
        key.push(byte);
        if i == 0 && index % 7 == 0 {
            key[0] = (index % 251) as u8;
        }
    }
    key
}

/// Variable-length binary value, including empty values.
fn make_value(rng: &mut Rng) -> Vec<u8> {
    let len = match rng.below(10) {
        0 => 0,
        1 => 1,
        2 => 2,
        3 => 17,
        4 => 64,
        5 => 200,
        6 => 700,
        7 => 1500,
        8 => 2400,
        _ => rng.below(300),
    };
    let mut value = Vec::with_capacity(len);
    for _ in 0..len {
        value.push((rng.next_u64() & 0xFF) as u8);
    }
    value
}

/// Apply a batch to the oracle with exact sequential semantics: later
/// mutations of the same key win, and a Delete of an absent key is a no-op.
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

/// Compare get, entries and bounded ranges against the oracle.
fn verify_against_oracle(
    tree: &mut PersistentBTree,
    oracle: &BTreeMap<Vec<u8>, Vec<u8>>,
    phase: &str,
) {
    // Full entries must match exactly, in order.
    let entries = tree.entries().expect("entries");
    let expected: Vec<(Vec<u8>, Vec<u8>)> = oracle
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    assert_eq!(entries, expected, "entries mismatch after {phase}");

    // Point lookups for every present key and for absent probes.
    for (key, value) in oracle.iter() {
        let got = tree.get(key).expect("get present");
        assert_eq!(got.as_ref(), Some(value), "get mismatch after {phase}");
    }
    let absent_probes: Vec<Vec<u8>> = vec![
        Vec::new(),
        vec![0x00],
        vec![0xFF; 64],
        vec![0x80, 0x00, 0x01],
        b"absent-key-probe".to_vec(),
    ];
    for probe in &absent_probes {
        if !oracle.contains_key(probe) {
            let got = tree.get(probe).expect("get absent");
            assert_eq!(got, None, "absent get mismatch after {phase}");
        }
    }

    // Bounded ranges: unbounded, one-sided, exact-key, empty and inverted.
    let keys: Vec<Vec<u8>> = oracle.keys().cloned().collect();
    let mut bounds: Vec<Option<Vec<u8>>> = vec![None];
    if !keys.is_empty() {
        bounds.push(Some(keys[0].clone()));
        bounds.push(Some(keys[keys.len() / 2].clone()));
        bounds.push(Some(keys[keys.len() - 1].clone()));
    }
    bounds.push(Some(vec![0x00]));
    bounds.push(Some(vec![0xFF; 32]));

    for lower in &bounds {
        for upper in &bounds {
            let lower_ref = lower.as_deref();
            let upper_ref = upper.as_deref();
            let got = tree
                .range(lower_ref, upper_ref)
                .expect("range scan");
            let expected_range: Vec<(Vec<u8>, Vec<u8>)> = if matches!(
                (lower_ref, upper_ref),
                (Some(lo), Some(hi)) if lo > hi
            ) {
                Vec::new()
            } else {
                oracle
                    .iter()
                    .filter(|(k, _)| {
                        lower_ref.is_none_or(|lo| k.as_slice() >= lo)
                            && upper_ref.is_none_or(|hi| k.as_slice() <= hi)
                    })
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect()
            };
            assert_eq!(
                got, expected_range,
                "range mismatch after {phase} for lower={lower:?} upper={upper:?}"
            );
        }
    }

    // The page-count diagnostic must agree with the returned rows.
    let (rows, pages) = tree
        .range_with_page_count(None, None)
        .expect("range with page count");
    assert_eq!(rows, expected, "unbounded range rows after {phase}");
    assert!(pages >= 1, "range scan must read at least the root page");
}

/// Reopen the database repeatedly and verify the oracle each time.
///
/// The writer owns an exclusive lifetime lock on the page file and manifest
/// lock inode, so every live owner must be dropped before reopening the same
/// directory. The caller hands back its tree; this function returns the
/// reopened handle so later phases can keep mutating it.
fn verify_after_reopens(
    tree: PersistentBTree,
    page_path: &Path,
    manifest_path: &Path,
    oracle: &BTreeMap<Vec<u8>, Vec<u8>>,
    phase: &str,
) -> PersistentBTree {
    drop(tree);
    let mut reopened = PersistentBTree::open(page_path, manifest_path)
        .expect("reopen persistent tree");
    verify_against_oracle(&mut reopened, oracle, &format!("{phase} reopen #0"));
    for attempt in 1..3 {
        drop(reopened);
        reopened = PersistentBTree::open(page_path, manifest_path)
            .expect("reopen persistent tree");
        verify_against_oracle(
            &mut reopened,
            oracle,
            &format!("{phase} reopen #{attempt}"),
        );
    }
    reopened
}

/// Build a batch of mixed inserts, replacements and deletes, including
/// repeated keys within the batch and deletes of absent keys.
fn build_mixed_batch(
    rng: &mut Rng,
    oracle: &BTreeMap<Vec<u8>, Vec<u8>>,
    existing_keys: &[Vec<u8>],
    op_count: usize,
) -> Vec<Mutation> {
    let mut ops = Vec::with_capacity(op_count);
    for i in 0..op_count {
        let choice = rng.below(10);
        if choice < 4 || existing_keys.is_empty() {
            // Insert a fresh variable-length key.
            let key = make_key(rng, i);
            ops.push(Mutation::Put(key, make_value(rng)));
        } else if choice < 7 {
            // Replace an existing key, sometimes with an empty value.
            let key = existing_keys[rng.below(existing_keys.len())].clone();
            let value = if rng.below(6) == 0 {
                Vec::new()
            } else {
                make_value(rng)
            };
            ops.push(Mutation::Put(key, value));
        } else if choice < 9 {
            // Delete an existing key.
            let key = existing_keys[rng.below(existing_keys.len())].clone();
            ops.push(Mutation::Delete(key));
        } else {
            // Delete a key that is absent from the oracle.
            let mut key = make_key(rng, i);
            while oracle.contains_key(&key) {
                key.push(0x5A);
            }
            ops.push(Mutation::Delete(key));
        }
    }
    ops
}

#[test]
fn task_119_variable_size_mutations_match_btreemap_oracle() {
    let dir = TempDir::new("variable-mutations");
    let page_path = dir.path().join("pages.opdb");
    let manifest_path = dir.path().join("root.manifest");

    let mut tree = PersistentBTree::create(&page_path, &manifest_path)
        .expect("create persistent tree");
    let mut oracle: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let mut rng = Rng::new(0x1190_2024_0B7E_E001);

    let mut total_ops = 0usize;
    let mut total_puts = 0usize;
    let mut total_deletes = 0usize;
    let mut total_absent_deletes = 0usize;
    let mut total_empty_values = 0usize;
    let mut total_repeated_keys = 0usize;

    // Phase 1: seed with a bounded number of variable-size inserts, including
    // empty values and keys that share prefixes.
    let seed_ops = 120usize;
    let mut seed_batch = Vec::with_capacity(seed_ops);
    for i in 0..seed_ops {
        let key = make_key(&mut rng, i);
        let value = if i % 11 == 0 {
            Vec::new()
        } else {
            make_value(&mut rng)
        };
        seed_batch.push(Mutation::Put(key, value));
    }
    total_puts += seed_batch.len();
    total_empty_values += seed_batch
        .iter()
        .filter(|op| matches!(op, Mutation::Put(_, v) if v.is_empty()))
        .count();
    total_ops += seed_batch.len();
    apply_oracle(&mut oracle, &seed_batch);
    tree.batch(&seed_batch).expect("seed batch");
    verify_against_oracle(&mut tree, &oracle, "seed");
    tree = verify_after_reopens(tree, &page_path, &manifest_path, &oracle, "seed");

    // Phase 2..=6: mixed batches that force replacements, deletes, repeated
    // keys within a batch and absent deletes across multiple tree levels.
    let phase_count = 5usize;
    for phase in 0..phase_count {
        let existing_keys: Vec<Vec<u8>> = oracle.keys().cloned().collect();
        let op_count = 90 + phase * 10;
        let mut batch = build_mixed_batch(&mut rng, &oracle, &existing_keys, op_count);

        // Deliberately repeat a key inside the batch so the last mutation wins.
        if let Some(first) = batch.first().cloned() {
            let repeated_key = match &first {
                Mutation::Put(k, _) | Mutation::Delete(k) => k.clone(),
            };
            batch.push(Mutation::Put(repeated_key.clone(), make_value(&mut rng)));
            batch.push(Mutation::Delete(repeated_key));
            total_repeated_keys += 2;
        }

        // Deliberately delete a key that is absent from the oracle.
        let mut absent = vec![0xAB, 0xCD, 0xEF, phase as u8];
        while oracle.contains_key(&absent) {
            absent.push(0x01);
        }
        batch.push(Mutation::Delete(absent));
        total_absent_deletes += 1;

        total_puts += batch
            .iter()
            .filter(|op| matches!(op, Mutation::Put(_, _)))
            .count();
        total_deletes += batch
            .iter()
            .filter(|op| matches!(op, Mutation::Delete(_)))
            .count();
        total_empty_values += batch
            .iter()
            .filter(|op| matches!(op, Mutation::Put(_, v) if v.is_empty()))
            .count();
        total_ops += batch.len();

        apply_oracle(&mut oracle, &batch);
        tree.batch(&batch).expect("mixed batch");
        verify_against_oracle(&mut tree, &oracle, &format!("phase {phase}"));
        tree = verify_after_reopens(
            tree,
            &page_path,
            &manifest_path,
            &oracle,
            &format!("phase {phase}"),
        );
    }

    // Phase 7: a single-key put and delete through the dedicated helpers,
    // including a delete of an absent key.
    let put_key = make_key(&mut rng, 9999);
    let put_value = make_value(&mut rng);
    let old = tree.put(put_key.clone(), put_value.clone()).expect("put");
    assert_eq!(old, oracle.get(&put_key).cloned(), "put returned old value");
    oracle.insert(put_key.clone(), put_value);
    total_puts += 1;
    total_ops += 1;
    verify_against_oracle(&mut tree, &oracle, "single put");

    let deleted = tree.delete(&put_key).expect("delete present");
    assert_eq!(deleted, oracle.remove(&put_key), "delete returned old value");
    total_deletes += 1;
    total_ops += 1;
    verify_against_oracle(&mut tree, &oracle, "single delete");

    let mut absent_key = vec![0xDE, 0xAD, 0xBE, 0xEF];
    while oracle.contains_key(&absent_key) {
        absent_key.push(0x00);
    }
    let deleted_absent = tree.delete(&absent_key).expect("delete absent");
    assert_eq!(deleted_absent, None, "absent delete returns None");
    total_absent_deletes += 1;
    total_deletes += 1;
    total_ops += 1;
    verify_against_oracle(&mut tree, &oracle, "single absent delete");

    // Final reopen check after all phases.
    let _tree = verify_after_reopens(tree, &page_path, &manifest_path, &oracle, "final");

    // Bound the workload and report operation counts.
    assert!(total_ops <= 1000, "workload must stay bounded: {total_ops}");
    assert!(oracle.len() <= 400, "oracle size must stay bounded: {}", oracle.len());
    assert!(total_puts > 0, "expected puts");
    assert!(total_deletes > 0, "expected deletes");
    assert!(total_absent_deletes > 0, "expected absent deletes");
    assert!(total_empty_values > 0, "expected empty values");
    assert!(total_repeated_keys > 0, "expected repeated keys in a batch");
    println!(
        "TASK-119 counts: total_ops={total_ops} puts={total_puts} deletes={total_deletes} \
         absent_deletes={total_absent_deletes} empty_values={total_empty_values} \
         repeated_keys={total_repeated_keys} final_rows={}",
        oracle.len()
    );
}
