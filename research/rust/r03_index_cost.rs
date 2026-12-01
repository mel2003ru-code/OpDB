use crate::btree_latency::{self, Distribution};
use opdb_core::btree::BTree;
use std::collections::BTreeMap;
use std::time::Instant;

const MAX_OPS: usize = 20_000;

#[derive(Debug)]
pub struct Failure { pub message: String, pub checks: usize }

#[derive(Debug)]
pub struct Report {
    pub seed: u64,
    pub rows: usize,
    pub ops: usize,
    pub mutations: usize,
    pub build_ns: u64,
    pub indexed_point: Distribution,
    pub scan_point: Distribution,
    pub indexed_range: Distribution,
    pub scan_range: Distribution,
    pub indexed_update: Distribution,
    pub scan_update: Distribution,
    pub verified_point: usize,
    pub verified_range: usize,
    pub verified_mutations: usize,
    pub oracle_row_checks: usize,
    pub scanned_rows: usize,
}

fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
    *state >> 32
}

fn key(id: u64) -> Vec<u8> { id.to_be_bytes().to_vec() }
fn value(id: u64, revision: u64) -> Vec<u8> { [id.to_be_bytes(), revision.to_be_bytes()].concat() }
fn elapsed(started: Instant) -> u64 { started.elapsed().as_nanos().min(u64::MAX as u128) as u64 }

fn entries(model: &BTreeMap<Vec<u8>, Vec<u8>>) -> Vec<(Vec<u8>, Vec<u8>)> {
    model.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
}

fn failure(message: &str, checks: usize) -> Failure { Failure { message: message.to_owned(), checks } }

pub fn run(seed: u64, ops: usize, key_groups: usize, inject_model_fault: bool) -> Result<Report, Failure> {
    if !(1..=MAX_OPS).contains(&ops) || !(2..=64).contains(&key_groups) {
        return Err(failure("R-RUST-08 workload bounds rejected", 0));
    }
    let rows = key_groups * 16;
    let mutations = (ops / 4).max(1);
    let mut scan_rows = Vec::with_capacity(rows);
    let mut model = BTreeMap::new();
    for id in 0..rows as u64 {
        let k = key(id);
        let v = value(id, 0);
        scan_rows.push((k.clone(), v.clone()));
        model.insert(k, v);
    }
    let build_started = Instant::now();
    let mut tree = BTree::new(4).map_err(|_| failure("invalid B-tree degree", 0))?;
    for (k, v) in &scan_rows { tree.insert(k.clone(), v.clone()); }
    let build_ns = elapsed(build_started);

    let mut state = seed;
    let mut update_ids = Vec::with_capacity(mutations);
    for _ in 0..mutations { update_ids.push(next(&mut state) as usize % rows); }
    let mut indexed_update_samples = Vec::with_capacity(mutations);
    let mut scan_update_samples = Vec::with_capacity(mutations);
    let mut verified_mutations = 0;
    let mut oracle_checks = 0;
    for (revision, id) in update_ids.into_iter().enumerate() {
        let k = key(id as u64);
        let v = value(id as u64, revision as u64 + 1);
        let started = Instant::now();
        tree.insert(k.clone(), v.clone());
        indexed_update_samples.push(elapsed(started));
        let started = Instant::now();
        if let Some(row) = scan_rows.iter_mut().find(|row| row.0 == k) { row.1 = v.clone(); }
        scan_update_samples.push(elapsed(started));
        model.insert(k, v);
        if tree.entries() != entries(&model) || scan_rows.iter().cloned().collect::<BTreeMap<_, _>>() != model {
            return Err(failure("R-RUST-08 update state differs from independent oracle", oracle_checks));
        }
        verified_mutations += 1;
        oracle_checks += model.len();
    }

    let mut point_specs = Vec::with_capacity(ops);
    let mut range_specs = Vec::with_capacity(ops);
    for _ in 0..ops {
        let id = next(&mut state) as usize % rows;
        let absent = next(&mut state) % 8 == 0;
        let point_key = if absent { key((rows + id) as u64) } else { key(id as u64) };
        let expected = model.get(&point_key).cloned();
        point_specs.push((point_key, expected));
        let low_id = next(&mut state) as usize % rows;
        let width = next(&mut state) as usize % (rows / 4 + 1);
        let high_id = low_id.saturating_add(width).min(rows - 1);
        let low = key(low_id as u64);
        let high = key(high_id as u64);
        let expected: Vec<_> = model.range(low.clone()..=high.clone()).map(|(k, v)| (k.clone(), v.clone())).collect();
        range_specs.push((low, high, expected));
    }

    let mut indexed_point_samples = Vec::with_capacity(ops);
    let mut scan_point_samples = Vec::with_capacity(ops);
    let mut indexed_range_samples = Vec::with_capacity(ops);
    let mut scan_range_samples = Vec::with_capacity(ops);
    let mut verified_point = 0;
    let mut verified_range = 0;
    let mut scanned_rows = 0usize;
    for (idx, (k, expected)) in point_specs.iter().enumerate() {
        let started = Instant::now();
        let actual = tree.get(k).map(ToOwned::to_owned);
        indexed_point_samples.push(elapsed(started));
        if actual != *expected { return Err(failure("indexed point result differs from oracle", oracle_checks)); }
        let started = Instant::now();
        let scanned = scan_rows.iter().find(|row| row.0 == *k).map(|row| row.1.clone());
        scan_point_samples.push(elapsed(started));
        scanned_rows = scanned_rows.saturating_add(scan_rows.iter().position(|row| row.0 == *k).map_or(rows, |position| position + 1));
        let expected_scan = if inject_model_fault && idx == 0 { Some(vec![0xff]) } else { expected.clone() };
        if scanned != expected_scan { return Err(failure("linear scan differs from independent oracle", oracle_checks)); }
        verified_point += 1;
    }
    for (low, high, expected) in &range_specs {
        let started = Instant::now();
        let actual = tree.range(Some(low), Some(high));
        indexed_range_samples.push(elapsed(started));
        if actual != *expected { return Err(failure("indexed range differs from oracle", oracle_checks)); }
        let started = Instant::now();
        let scanned: Vec<_> = scan_rows.iter().filter(|(k, _)| k >= low && k <= high).cloned().collect();
        scan_range_samples.push(elapsed(started));
        scanned_rows = scanned_rows.saturating_add(rows);
        if scanned != *expected { return Err(failure("linear range scan differs from independent oracle", oracle_checks)); }
        verified_range += 1;
    }

    Ok(Report {
        seed, rows, ops, mutations, build_ns,
        indexed_point: btree_latency::summarize(indexed_point_samples),
        scan_point: btree_latency::summarize(scan_point_samples),
        indexed_range: btree_latency::summarize(indexed_range_samples),
        scan_range: btree_latency::summarize(scan_range_samples),
        indexed_update: btree_latency::summarize(indexed_update_samples),
        scan_update: btree_latency::summarize(scan_update_samples),
        verified_point, verified_range, verified_mutations, oracle_row_checks: oracle_checks, scanned_rows,
    })
}
