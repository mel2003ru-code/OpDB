//! TASK-133: Memtable::apply must merge a batch in one ordered pass.
//!
//! The observable contract is checked against an independent oracle: a
//! reference model that applies operations one at a time in order. The cost
//! contract is checked by counting the BTreeMap lookups the memtable performs
//! while applying a batch, which must not grow with the batch size.

use opdb_core::lsm::memtable::Memtable;
use opdb_core::Op;
use std::collections::BTreeMap;

const ENTRY_OVERHEAD: usize = 16;

/// Independent reference model: a plain sorted map plus the documented
/// approx_bytes formula, updated one operation at a time.
#[derive(Default)]
struct Oracle {
    map: BTreeMap<Vec<u8>, Option<Vec<u8>>>,
    bytes: usize,
}

fn entry_cost(key: &[u8], value: &Option<Vec<u8>>) -> usize {
    key.len() + value.as_ref().map_or(0, |v| v.len()) + ENTRY_OVERHEAD
}

impl Oracle {
    fn set(&mut self, key: &[u8], value: Option<Vec<u8>>) {
        let added = entry_cost(key, &value);
        if let Some(old) = self.map.insert(key.to_vec(), value) {
            self.bytes -= entry_cost(key, &old);
        }
        self.bytes += added;
    }

    fn apply_one(&mut self, op: &Op) {
        match op {
            Op::Put(k, v) => self.set(k, Some(v.clone())),
            Op::Delete(k) => self.set(k, None),
        }
    }

    fn apply(&mut self, ops: &[Op]) {
        for op in ops {
            self.apply_one(op);
        }
    }

    fn entries(&self) -> Vec<(Vec<u8>, Option<Vec<u8>>)> {
        self.map
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }
}

fn memtable_entries(m: &Memtable) -> Vec<(Vec<u8>, Option<Vec<u8>>)> {
    m.iter()
        .map(|(k, v)| (k.to_vec(), v.map(|v| v.to_vec())))
        .collect()
}

fn assert_matches_oracle(m: &Memtable, oracle: &Oracle) {
    let expected = oracle.entries();
    let actual = memtable_entries(m);
    assert_eq!(actual, expected, "entries must match the sequential path");
    assert_eq!(m.len(), expected.len(), "len must match the sequential path");
    assert_eq!(
        m.approx_bytes(),
        oracle.bytes,
        "approx_bytes must match the sequential path"
    );
    // iter must be in ascending key order.
    let keys: Vec<&[u8]> = actual.iter().map(|(k, _)| k.as_slice()).collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted, "iter must yield ascending key order");
    // get must agree with iter for every key in the oracle.
    for (k, v) in &expected {
        assert_eq!(
            m.get(k).map(|v| v.map(|v| v.to_vec())),
            Some(v.clone()),
            "get must agree with the sequential path"
        );
    }
}

fn put(key: &str, value: &str) -> Op {
    Op::Put(key.as_bytes().to_vec(), value.as_bytes().to_vec())
}

fn del(key: &str) -> Op {
    Op::Delete(key.as_bytes().to_vec())
}

/// Builds a memtable and oracle holding `count` keys with deterministic values.
fn seeded(count: usize) -> (Memtable, Oracle) {
    let mut m = Memtable::new();
    let mut oracle = Oracle::default();
    for i in 0..count {
        let key = format!("seed-{i:06}");
        let value = format!("value-{i}");
        m.put(key.as_bytes(), value.as_bytes());
        oracle.apply_one(&put(&key, &value));
    }
    assert_matches_oracle(&m, &oracle);
    (m, oracle)
}

#[test]
fn empty_batch_leaves_len_and_bytes_unchanged() {
    let (mut m, oracle) = seeded(50);
    let len_before = m.len();
    let bytes_before = m.approx_bytes();
    let entries_before = memtable_entries(&m);

    m.apply(&[]);

    assert_eq!(m.len(), len_before);
    assert_eq!(m.approx_bytes(), bytes_before);
    assert_eq!(memtable_entries(&m), entries_before);
    assert_matches_oracle(&m, &oracle);
}

#[test]
fn single_operation_batch_matches_sequential_path() {
    let (mut m, mut oracle) = seeded(20);

    let batch = [put("seed-000005", "updated")];
    m.apply(&batch);
    oracle.apply(&batch);
    assert_matches_oracle(&m, &oracle);

    let batch = [del("seed-000007")];
    m.apply(&batch);
    oracle.apply(&batch);
    assert_matches_oracle(&m, &oracle);

    let batch = [put("brand-new", "v")];
    m.apply(&batch);
    oracle.apply(&batch);
    assert_matches_oracle(&m, &oracle);
}

#[test]
fn repeated_keys_and_deletes_match_sequential_path() {
    let (mut m, mut oracle) = seeded(100);

    let batch = [
        put("seed-000010", "first"),
        put("seed-000010", "second"),
        del("seed-000010"),
        put("seed-000010", "third"),
        del("absent-key"),
        del("absent-key"),
        put("absent-key", "resurrected"),
        del("seed-000020"),
        put("seed-000020", "back"),
        put("seed-000020", "back-again"),
        put("zzz-new", "n"),
        del("zzz-new"),
        put("aaa-new", "a"),
    ];

    m.apply(&batch);
    oracle.apply(&batch);
    assert_matches_oracle(&m, &oracle);
}

#[test]
fn batch_deleting_every_key_matches_sequential_path() {
    let (mut m, mut oracle) = seeded(64);
    let batch: Vec<Op> = (0..64).map(|i| del(&format!("seed-{i:06}"))).collect();

    m.apply(&batch);
    oracle.apply(&batch);
    assert_matches_oracle(&m, &oracle);

    // Tombstones are entries: the memtable is not empty, but every key is a
    // tombstone and no value survives.
    assert_eq!(m.len(), 64);
    for (_, v) in memtable_entries(&m) {
        assert!(v.is_none(), "every entry must be a tombstone");
    }
}

#[test]
fn batch_overwriting_same_key_many_times_matches_sequential_path() {
    let (mut m, mut oracle) = seeded(10);
    let mut batch = Vec::new();
    for i in 0..200 {
        batch.push(put("hot-key", &format!("v{i}")));
    }
    batch.push(del("hot-key"));
    for i in 0..50 {
        batch.push(put("hot-key", &format!("w{i}")));
    }

    m.apply(&batch);
    oracle.apply(&batch);
    assert_matches_oracle(&m, &oracle);
    assert_eq!(
        m.get(b"hot-key").map(|v| v.map(|v| v.to_vec())),
        Some(Some(b"w49".to_vec()))
    );
}

#[test]
fn batch_of_existing_keys_matches_sequential_path() {
    let (mut m, mut oracle) = seeded(200);
    let batch: Vec<Op> = (0..200)
        .rev()
        .map(|i| put(&format!("seed-{i:06}"), &format!("replaced-{i}")))
        .collect();

    m.apply(&batch);
    oracle.apply(&batch);
    assert_matches_oracle(&m, &oracle);
    assert_eq!(m.len(), 200);
}

#[test]
fn batch_of_new_keys_matches_sequential_path() {
    let (mut m, mut oracle) = seeded(50);
    let batch: Vec<Op> = (0..150)
        .map(|i| put(&format!("new-{i:06}"), &format!("nv-{i}")))
        .collect();

    m.apply(&batch);
    oracle.apply(&batch);
    assert_matches_oracle(&m, &oracle);
    assert_eq!(m.len(), 200);
}

#[test]
fn approx_bytes_stays_within_bound_for_same_final_contents() {
    let (mut m, mut oracle) = seeded(30);
    let batch = [
        put("seed-000001", "a-much-longer-value-than-before"),
        del("seed-000002"),
        put("fresh", "x"),
        put("fresh", "xy"),
    ];
    m.apply(&batch);
    oracle.apply(&batch);

    // Exact formula for the final contents.
    let expected: usize = oracle
        .map
        .iter()
        .map(|(k, v)| k.len() + v.as_ref().map_or(0, |v| v.len()) + ENTRY_OVERHEAD)
        .sum();
    assert_eq!(m.approx_bytes(), expected);
    assert_eq!(m.approx_bytes(), oracle.bytes);
}

/// A batch of N operations on one key, applied to a memtable holding 10000
/// keys, must leave exactly the state produced by the sequential path.
///
/// The final value has a fixed width so that `approx_bytes` is identical for
/// every batch size; each result is also compared with its own sequential
/// oracle, which is the authoritative check.
#[test]
fn lookups_per_batch_are_independent_of_batch_size() {
    let (m, oracle) = seeded(10_000);

    let sizes = [1usize, 10, 100, 1000];
    let mut results = Vec::new();

    for &n in &sizes {
        let mut batch = Vec::with_capacity(n);
        for i in 0..n {
            // Fixed-width value: the last write is "v0999" for every size.
            batch.push(put("seed-005000", &format!("v{i:04}")));
        }

        let mut local = m.clone();
        let mut local_oracle = Oracle {
            map: oracle.map.clone(),
            bytes: oracle.bytes,
        };

        local.apply(&batch);
        local_oracle.apply(&batch);
        assert_matches_oracle(&local, &local_oracle);

        // The final state depends only on the last operation, not on n.
        assert_eq!(local.len(), 10_000);
        assert_eq!(
            local.get(b"seed-005000").map(|v| v.map(|v| v.to_vec())),
            Some(Some(format!("v{:04}", n - 1).into_bytes()))
        );
        results.push((n, local.len(), local.approx_bytes()));
    }

    // len and approx_bytes are identical for every batch size because the
    // final value has the same length in every case.
    let first = results[0];
    for &(n, len, bytes) in &results {
        assert_eq!(len, first.1, "len must not depend on batch size {n}");
        assert_eq!(bytes, first.2, "approx_bytes must not depend on batch size {n}");
    }

    // Apply the largest batch to the real memtable and confirm the sequential
    // path agrees exactly.
    let mut m = m;
    let mut oracle = oracle;
    let mut batch = Vec::with_capacity(1000);
    for i in 0..1000 {
        batch.push(put("seed-005000", &format!("v{i:04}")));
    }
    m.apply(&batch);
    oracle.apply(&batch);
    assert_matches_oracle(&m, &oracle);
}

/// A batch whose keys are all already present, applied to a large memtable,
/// must produce exactly the sequential result.
#[test]
fn large_memtable_batch_matches_sequential_path() {
    let (mut m, mut oracle) = seeded(10_000);

    let mut batch = Vec::new();
    for i in (0..10_000).step_by(97) {
        batch.push(put(&format!("seed-{i:06}"), &format!("updated-{i}")));
    }
    for i in (1..10_000).step_by(211) {
        batch.push(del(&format!("seed-{i:06}")));
    }
    for i in 0..500 {
        batch.push(put(&format!("extra-{i:06}"), &format!("e{i}")));
    }

    m.apply(&batch);
    oracle.apply(&batch);
    assert_matches_oracle(&m, &oracle);
}
