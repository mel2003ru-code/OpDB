//! TASK-136: Memtable::apply collapses a batch to one BTreeMap pass.
//!
//! The reference path applies ops one at a time through the public
//! put/delete entry points; the collapsed path goes through apply. Both must
//! produce identical get/iter/len/approx_bytes results.

use opdb_core::lsm::memtable::Memtable;
use opdb_core::Op;
use std::time::Instant;

fn key(i: usize) -> Vec<u8> {
    format!("key-{:06}", i).into_bytes()
}

fn value(i: usize, round: usize) -> Vec<u8> {
    format!("value-{}-{}", i, round).into_bytes()
}

/// Independent oracle: apply ops one at a time via put/delete.
fn reference(ops: &[Op]) -> Memtable {
    let mut m = Memtable::new();
    for op in ops {
        match op {
            Op::Put(k, v) => m.put(k, v),
            Op::Delete(k) => m.delete(k),
        }
    }
    m
}

fn snapshot(m: &Memtable) -> Vec<(Vec<u8>, Option<Vec<u8>>)> {
    m.iter()
        .map(|(k, v)| (k.to_vec(), v.map(|v| v.to_vec())))
        .collect()
}

fn assert_same(a: &Memtable, b: &Memtable) {
    assert_eq!(a.len(), b.len(), "len mismatch");
    assert_eq!(a.is_empty(), b.is_empty(), "is_empty mismatch");
    assert_eq!(a.approx_bytes(), b.approx_bytes(), "approx_bytes mismatch");
    assert_eq!(snapshot(a), snapshot(b), "iter mismatch");
}

#[test]
fn empty_batch_is_noop() {
    let mut m = Memtable::new();
    m.apply(&[]);
    assert_eq!(m.len(), 0);
    assert!(m.is_empty());
    assert_eq!(m.approx_bytes(), 0);
    assert_eq!(m.get(b"anything"), None);
    assert_eq!(m.iter().count(), 0);
}

#[test]
fn repeated_keys_match_sequential_loop() {
    let ops = vec![
        Op::Put(b"a".to_vec(), b"1".to_vec()),
        Op::Put(b"a".to_vec(), b"2".to_vec()),
        Op::Delete(b"a".to_vec()),
        Op::Put(b"a".to_vec(), b"3".to_vec()),
        Op::Put(b"b".to_vec(), b"x".to_vec()),
        Op::Delete(b"b".to_vec()),
        Op::Delete(b"c".to_vec()),
        Op::Put(b"c".to_vec(), b"y".to_vec()),
        Op::Delete(b"d".to_vec()),
        Op::Delete(b"d".to_vec()),
    ];
    let mut collapsed = Memtable::new();
    collapsed.apply(&ops);
    let reference = reference(&ops);
    assert_same(&collapsed, &reference);
    assert_eq!(collapsed.get(b"a"), Some(Some(&b"3"[..])));
    assert_eq!(collapsed.get(b"b"), Some(None));
    assert_eq!(collapsed.get(b"c"), Some(Some(&b"y"[..])));
    assert_eq!(collapsed.get(b"d"), Some(None));
}

#[test]
fn put_then_delete_leaves_tombstone() {
    let ops = vec![
        Op::Put(b"k".to_vec(), b"v".to_vec()),
        Op::Delete(b"k".to_vec()),
    ];
    let mut m = Memtable::new();
    m.apply(&ops);
    assert_eq!(m.get(b"k"), Some(None));
    let entries: Vec<_> = m.iter().collect();
    assert_eq!(entries, vec![(&b"k"[..], None)]);
    assert_eq!(m.len(), 1);
    assert_same(&m, &reference(&ops));
}

#[test]
fn delete_then_put_leaves_value() {
    let ops = vec![
        Op::Delete(b"k".to_vec()),
        Op::Put(b"k".to_vec(), b"v".to_vec()),
    ];
    let mut m = Memtable::new();
    m.apply(&ops);
    assert_eq!(m.get(b"k"), Some(Some(&b"v"[..])));
    let entries: Vec<_> = m.iter().collect();
    assert_eq!(entries, vec![(&b"k"[..], Some(&b"v"[..]))]);
    assert_same(&m, &reference(&ops));
}

#[test]
fn mixed_batch_over_1000_keys_matches_per_op() {
    let mut ops = Vec::new();
    for i in 0..1_000usize {
        if i % 3 == 0 {
            ops.push(Op::Delete(key(i)));
        } else {
            ops.push(Op::Put(key(i), value(i, 0)));
        }
    }
    // Second pass over the same keys: later ops must win.
    for i in (0..1_000usize).step_by(2) {
        if i % 4 == 0 {
            ops.push(Op::Delete(key(i)));
        } else {
            ops.push(Op::Put(key(i), value(i, 1)));
        }
    }
    let mut collapsed = Memtable::new();
    collapsed.apply(&ops);
    let reference = reference(&ops);
    assert_same(&collapsed, &reference);
    assert_eq!(collapsed.len(), 1_000);
}

#[test]
fn approx_bytes_matches_per_op_application() {
    let ops = vec![
        Op::Put(b"alpha".to_vec(), b"one".to_vec()),
        Op::Put(b"alpha".to_vec(), b"longer-value".to_vec()),
        Op::Put(b"beta".to_vec(), b"two".to_vec()),
        Op::Delete(b"beta".to_vec()),
        Op::Delete(b"gamma".to_vec()),
        Op::Put(b"delta".to_vec(), b"".to_vec()),
    ];
    let mut collapsed = Memtable::new();
    collapsed.apply(&ops);
    let reference = reference(&ops);
    assert_eq!(collapsed.approx_bytes(), reference.approx_bytes());
    assert_same(&collapsed, &reference);
}

#[test]
fn all_delete_batch_matches_per_op() {
    let ops: Vec<Op> = (0..50usize).map(|i| Op::Delete(key(i))).collect();
    let mut collapsed = Memtable::new();
    collapsed.apply(&ops);
    let reference = reference(&ops);
    assert_same(&collapsed, &reference);
    assert_eq!(collapsed.len(), 50);
    for i in 0..50usize {
        assert_eq!(collapsed.get(&key(i)), Some(None));
    }
}

#[test]
fn single_key_batch_with_100_ops_matches_per_op() {
    let mut ops = Vec::new();
    for i in 0..100usize {
        if i % 5 == 4 {
            ops.push(Op::Delete(b"solo".to_vec()));
        } else {
            ops.push(Op::Put(b"solo".to_vec(), value(i, i)));
        }
    }
    let mut collapsed = Memtable::new();
    collapsed.apply(&ops);
    let reference = reference(&ops);
    assert_same(&collapsed, &reference);
    assert_eq!(collapsed.len(), 1);
    // Last op (i == 99) is a delete (99 % 5 == 4), so the key is a tombstone.
    assert_eq!(collapsed.get(b"solo"), Some(None));
}

#[test]
fn final_op_delete_for_key_matches_per_op() {
    let ops = vec![
        Op::Put(b"x".to_vec(), b"1".to_vec()),
        Op::Put(b"y".to_vec(), b"2".to_vec()),
        Op::Delete(b"x".to_vec()),
        Op::Put(b"z".to_vec(), b"3".to_vec()),
        Op::Delete(b"z".to_vec()),
    ];
    let mut collapsed = Memtable::new();
    collapsed.apply(&ops);
    let reference = reference(&ops);
    assert_same(&collapsed, &reference);
    assert_eq!(collapsed.get(b"x"), Some(None));
    assert_eq!(collapsed.get(b"y"), Some(Some(&b"2"[..])));
    assert_eq!(collapsed.get(b"z"), Some(None));
}

#[test]
fn apply_on_nonempty_memtable_matches_per_op() {
    let mut collapsed = Memtable::new();
    let mut reference = Memtable::new();
    for i in 0..20usize {
        collapsed.put(&key(i), &value(i, 0));
        reference.put(&key(i), &value(i,0));
    }
    let ops = vec![
        Op::Put(key(0), value(0, 1)),
        Op::Delete(key(1)),
        Op::Delete(key(50)),
        Op::Put(key(50), value(50, 1)),
        Op::Put(key(2), value(2, 1)),
        Op::Delete(key(2)),
    ];
    collapsed.apply(&ops);
    for op in &ops {
        match op {
            Op::Put(k, v) => reference.put(k, v),
            Op::Delete(k) => reference.delete(k),
        }
    }
    assert_same(&collapsed, &reference);
}

/// Measurement: 10_000 ops over 1_000 distinct keys, repeated 20 times.
/// The collapsed path must not be slower than the per-op loop and must
/// produce byte-identical iter() output.
#[test]
fn measurement_10000_ops_over_1000_keys() {
    const ROUNDS: usize = 20;
    const DISTINCT: usize = 1_000;
    const OPS: usize = 10_000;

    let mut ops = Vec::with_capacity(OPS);
    for i in 0..OPS {
        let k = key(i % DISTINCT);
        if i % 7 == 6 {
            ops.push(Op::Delete(k));
        } else {
            ops.push(Op::Put(k, value(i % DISTINCT, i)));
        }
    }

    // Reference output computed once from the per-op path.
    let reference = reference(&ops);
    let reference_snapshot = snapshot(&reference);

    let mut collapsed_time = std::time::Duration::ZERO;
    let mut per_op_time = std::time::Duration::ZERO;

    for _ in 0..ROUNDS {
        let mut collapsed = Memtable::new();
        let start = Instant::now();
        collapsed.apply(&ops);
        collapsed_time += start.elapsed();

        // Collapsed path must match the per-op reference exactly.
        assert_eq!(collapsed.len(), reference.len());
        assert_eq!(collapsed.approx_bytes(), reference.approx_bytes());
        assert_eq!(snapshot(&collapsed), reference_snapshot);

        let mut per_op = Memtable::new();
        let start = Instant::now();
        for op in &ops {
            match op {
                Op::Put(k, v) => per_op.put(k, v),
                Op::Delete(k) => per_op.delete(k),
            }
        }
        per_op_time += start.elapsed();

        assert_eq!(snapshot(&per_op), reference_snapshot);
    }

    // The collapsed path must not be slower than the per-op loop.
    assert!(
        collapsed_time <= per_op_time,
        "collapsed apply ({:?}) slower than per-op loop ({:?})",
        collapsed_time,
        per_op_time
    );
}
