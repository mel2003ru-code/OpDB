//! TASK-134: measure one-pass `Memtable::apply` against per-op
//! `Memtable::put`/`Memtable::delete` on identical batches, and check that both
//! paths agree with each other and with an independent `BTreeMap` oracle.
//!
//! Timings are reported, never asserted, except the 1.2x threshold at N=512,
//! which is printed as a pass/fail line rather than failing the test.

use opdb_core::lsm::memtable::Memtable;
use opdb_core::Op;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

const BATCH_SIZES: [usize; 4] = [1, 8, 64, 512];
const KEY_SPACE: usize = 64;
const ROUNDS: usize = 25;
const THRESHOLD_RATIO: f64 = 0.83;

/// Deterministic key space: fixed-width keys so ordering is bytewise and stable.
fn key(index: usize) -> Vec<u8> {
    format!("k{:04}", index % KEY_SPACE).into_bytes()
}

fn value(index: usize) -> Vec<u8> {
    format!("v{:04}", index).into_bytes()
}

/// Builds the same batch for every size. The first operations deliberately
/// include a duplicate key, an overwrite, and a delete of a key inserted
/// earlier in the same batch; later operations cycle over the fixed key space.
/// At N=1 only the first operation fits, so the duplicate/overwrite/delete
/// edge cases are exercised by the dedicated tests and by N>=8.
fn build_batch(n: usize) -> Vec<Op> {
    let mut ops = Vec::with_capacity(n);
    let mut i = 0usize;
    while ops.len() < n {
        let op = match i {
            0 => Op::Put(key(0), value(0)),
            1 => Op::Put(key(0), value(1)), // duplicate key, overwrite
            2 => Op::Delete(key(0)),        // delete of a key inserted earlier
            3 => Op::Put(key(1), value(2)),
            4 => Op::Put(key(1), value(3)), // overwrite
            5 => Op::Delete(key(2)),        // delete of a never-inserted key
            _ => {
                let k = i % KEY_SPACE;
                if i % 5 == 4 {
                    Op::Delete(key(k))
                } else {
                    Op::Put(key(k), value(i))
                }
            }
        };
        ops.push(op);
        i += 1;
    }
    ops
}

fn apply_one_pass(ops: &[Op]) -> Memtable {
    let mut mem = Memtable::new();
    mem.apply(ops);
    mem
}

fn apply_per_op(ops: &[Op]) -> Memtable {
    let mut mem = Memtable::new();
    for op in ops {
        match op {
            Op::Put(k, v) => mem.put(k, v),
            Op::Delete(k) => mem.delete(k),
        }
    }
    mem
}

/// Independent oracle: last write wins, `None` is a tombstone.
fn oracle(ops: &[Op]) -> BTreeMap<Vec<u8>, Option<Vec<u8>>> {
    let mut map = BTreeMap::new();
    for op in ops {
        match op {
            Op::Put(k, v) => {
                map.insert(k.clone(), Some(v.clone()));
            }
            Op::Delete(k) => {
                map.insert(k.clone(), None);
            }
        }
    }
    map
}

fn snapshot(mem: &Memtable) -> Vec<(Vec<u8>, Option<Vec<u8>>)> {
    mem.iter()
        .map(|(k, v)| (k.to_vec(), v.map(|v| v.to_vec())))
        .collect()
}

fn oracle_snapshot(map: &BTreeMap<Vec<u8>, Option<Vec<u8>>>) -> Vec<(Vec<u8>, Option<Vec<u8>>)> {
    map.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
}

/// Asserts both paths agree with each other and with the oracle for every key
/// touched by the batch, plus the full ordered iteration.
fn assert_paths_agree(ops: &[Op], one_pass: &Memtable, per_op: &Memtable) {
    let expected = oracle(ops);

    let mut touched: Vec<Vec<u8>> = Vec::new();
    for op in ops {
        let k = match op {
            Op::Put(k, _) => k,
            Op::Delete(k) => k,
        };
        if !touched.iter().any(|t| t == k) {
            touched.push(k.clone());
        }
    }

    for k in &touched {
        let a = one_pass.get(k);
        let b = per_op.get(k);
        assert_eq!(a, b, "get() differs between paths for key {:?}", k);
        let want = expected.get(k).map(|v| v.as_deref());
        assert_eq!(a, want, "get() differs from oracle for key {:?}", k);
    }

    // A key outside the batch must be unknown on both paths.
    let absent = b"zzzz-absent";
    assert_eq!(one_pass.get(absent), None);
    assert_eq!(per_op.get(absent), None);

    assert_eq!(snapshot(one_pass), snapshot(per_op), "iter() differs between paths");
    assert_eq!(snapshot(one_pass), oracle_snapshot(&expected), "iter() differs from oracle");

    assert_eq!(one_pass.len(), per_op.len(), "len() differs between paths");
    assert_eq!(one_pass.len(), expected.len(), "len() differs from oracle");
    assert_eq!(
        one_pass.approx_bytes(),
        per_op.approx_bytes(),
        "approx_bytes() differs between paths"
    );

    // Independent byte accounting: key len + value len (0 for tombstone) + 16.
    let expected_bytes: usize = expected
        .iter()
        .map(|(k, v)| k.len() + v.as_ref().map_or(0, |v| v.len()) + 16)
        .sum();
    assert_eq!(
        one_pass.approx_bytes(),
        expected_bytes,
        "approx_bytes() differs from oracle"
    );
}

fn time_one_pass(ops: &[Op]) -> Duration {
    let start = Instant::now();
    let mem = apply_one_pass(ops);
    let elapsed = start.elapsed();
    std::hint::black_box(&mem);
    elapsed
}

fn time_per_op(ops: &[Op]) -> Duration {
    let start = Instant::now();
    let mem = apply_per_op(ops);
    let elapsed = start.elapsed();
    std::hint::black_box(&mem);
    elapsed
}

#[test]
fn one_pass_matches_per_op_and_oracle_for_every_batch_size() {
    for &n in &BATCH_SIZES {
        let ops = build_batch(n);
        assert_eq!(ops.len(), n);

        let one_pass = apply_one_pass(&ops);
        let per_op = apply_per_op(&ops);
        assert_paths_agree(&ops, &one_pass, &per_op);
    }
}

#[test]
fn duplicate_overwrite_and_delete_within_one_batch() {
    let ops = vec![
        Op::Put(b"a".to_vec(), b"1".to_vec()),
        Op::Put(b"a".to_vec(), b"2".to_vec()), // overwrite
        Op::Delete(b"a".to_vec()),              // delete of earlier insert
        Op::Put(b"b".to_vec(), b"3".to_vec()),
        Op::Put(b"b".to_vec(), b"4".to_vec()), // overwrite
        Op::Delete(b"c".to_vec()),              // delete of never-inserted key
    ];

    let one_pass = apply_one_pass(&ops);
    let per_op = apply_per_op(&ops);
    assert_paths_agree(&ops, &one_pass, &per_op);

    // Explicit expectations for the failure cases named in the task.
    assert_eq!(one_pass.get(b"a"), Some(None));
    assert_eq!(per_op.get(b"a"), Some(None));
    assert_eq!(one_pass.get(b"b"), Some(Some(b"4".as_slice())));
    assert_eq!(per_op.get(b"b"), Some(Some(b"4".as_slice())));
    assert_eq!(one_pass.get(b"c"), Some(None));
    assert_eq!(per_op.get(b"c"), Some(None));
    assert_eq!(one_pass.len(), 3);
    assert_eq!(per_op.len(), 3);
}

#[test]
fn delete_of_never_inserted_key_is_a_tombstone_on_both_paths() {
    let ops = vec![Op::Delete(b"ghost".to_vec())];

    let one_pass = apply_one_pass(&ops);
    let per_op = apply_per_op(&ops);
    assert_paths_agree(&ops, &one_pass, &per_op);

    assert_eq!(one_pass.get(b"ghost"), Some(None));
    assert_eq!(per_op.get(b"ghost"), Some(None));
    assert_eq!(one_pass.len(), 1);
    assert_eq!(per_op.len(), 1);
}

#[test]
fn batch_of_only_deletes_keeps_len_consistent_with_distinct_keys() {
    let ops = vec![
        Op::Delete(b"d1".to_vec()),
        Op::Delete(b"d2".to_vec()),
        Op::Delete(b"d1".to_vec()), // duplicate delete
        Op::Delete(b"d3".to_vec()),
    ];

    let one_pass = apply_one_pass(&ops);
    let per_op = apply_per_op(&ops);
    assert_paths_agree(&ops, &one_pass, &per_op);

    let distinct = 3;
    assert_eq!(one_pass.len(), distinct);
    assert_eq!(per_op.len(), distinct);
    for k in [b"d1".as_slice(), b"d2".as_slice(), b"d3".as_slice()] {
        assert_eq!(one_pass.get(k), Some(None));
        assert_eq!(per_op.get(k), Some(None));
    }
}

#[test]
fn empty_batch_leaves_memtable_empty_on_both_paths() {
    let ops: Vec<Op> = Vec::new();

    let one_pass = apply_one_pass(&ops);
    let per_op = apply_per_op(&ops);
    assert_paths_agree(&ops, &one_pass, &per_op);

    assert!(one_pass.is_empty());
    assert!(per_op.is_empty());
    assert_eq!(one_pass.len(), 0);
    assert_eq!(per_op.len(), 0);
    assert_eq!(one_pass.approx_bytes(), 0);
    assert_eq!(per_op.approx_bytes(), 0);
}

#[test]
fn measure_one_pass_vs_per_op_cost() {
    println!("TASK-134 memtable batch apply cost (rounds={ROUNDS}, key_space={KEY_SPACE})");
    println!(
        "{:>6} {:>14} {:>14} {:>8} {:>12} {:>12}",
        "N", "per_op_ns", "one_pass_ns", "ratio", "bytes_per_op", "bytes_one_pass"
    );

    let mut ratio_at_512: Option<f64> = None;
    let mut bytes_identical_everywhere = true;

    for &n in &BATCH_SIZES {
        let ops = build_batch(n);

        // Correctness first: both paths must agree with each other and the oracle.
        let one_pass = apply_one_pass(&ops);
        let per_op = apply_per_op(&ops);
        assert_paths_agree(&ops, &one_pass, &per_op);

        let bytes_one_pass = one_pass.approx_bytes();
        let bytes_per_op = per_op.approx_bytes();
        if bytes_one_pass != bytes_per_op {
            bytes_identical_everywhere = false;
        }

        // Warm up both paths before timing.
        std::hint::black_box(time_one_pass(&ops));
        std::hint::black_box(time_per_op(&ops));

        let mut per_op_total = Duration::ZERO;
        let mut one_pass_total = Duration::ZERO;
        for round in 0..ROUNDS {
            // Alternate order to reduce systematic bias.
            if round % 2 == 0 {
                per_op_total += time_per_op(&ops);
                one_pass_total += time_one_pass(&ops);
            } else {
                one_pass_total += time_one_pass(&ops);
                per_op_total += time_per_op(&ops);
            }
        }

        let per_op_ns = per_op_total.as_nanos() as f64 / ROUNDS as f64;
        let one_pass_ns = one_pass_total.as_nanos() as f64 / ROUNDS as f64;
        let ratio = if per_op_ns > 0.0 {
            one_pass_ns / per_op_ns
        } else {
            f64::NAN
        };

        println!(
            "{:>6} {:>14.1} {:>14.1} {:>8.3} {:>12} {:>12}",
            n, per_op_ns, one_pass_ns, ratio, bytes_per_op, bytes_one_pass
        );

        if n == 512 {
            ratio_at_512 = Some(ratio);
        }
    }

    println!(
        "approx_bytes identical at every size: {}",
        if bytes_identical_everywhere { "yes" } else { "NO" }
    );

    match ratio_at_512 {
        Some(ratio) => {
            let faster = ratio <= THRESHOLD_RATIO;
            println!(
                "N=512 one-pass/per-op ratio {:.3} (threshold <= {:.2}): {}",
                ratio,
                THRESHOLD_RATIO,
                if faster { "PASS (one-pass >= 1.2x faster)" } else { "FAIL (not >= 1.2x faster)" }
            );
            if ratio >= 1.0 {
                println!("N=512 hypothesis falsified: one-pass is not faster than per-op");
            }
        }
        None => println!("N=512 ratio unavailable"),
    }

    // Deterministic assertions only: timings are reported, not asserted.
    assert!(bytes_identical_everywhere, "approx_bytes must match at every batch size");
}
