use crate::btree_latency::{self, Distribution};
use opdb_core::btree::BTree;
use std::collections::BTreeMap;
use std::time::Instant;

const INITIAL_ROWS: u64 = 150;
const ID_LIMIT: u64 = 190;
const MAX_OPS: usize = 5_000;

#[derive(Debug, Default)]
pub struct Stats {
    pub steps: usize,
    pub inserted: usize,
    pub replaced: usize,
    pub deleted: usize,
    pub missing_deletes: usize,
    pub aggregate_checks: usize,
    pub oracle_row_checks: usize,
}

#[derive(Debug)]
pub struct Failure {
    pub message: String,
    pub stats: Stats,
}

#[derive(Debug)]
pub struct Report {
    pub seed: u64,
    pub steps: usize,
    pub groups: usize,
    pub initial_rows: usize,
    pub build_ns: u64,
    pub stats: Stats,
    pub maintenance: Distribution,
    pub scanned: Distribution,
    pub indexed: Distribution,
}

fn next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state >> 32
}

fn key(id: u64) -> Vec<u8> {
    id.to_be_bytes().to_vec()
}

fn value(tenant: u8, amount: i64) -> Vec<u8> {
    let mut encoded = Vec::with_capacity(9);
    encoded.push(tenant);
    encoded.extend_from_slice(&amount.to_be_bytes());
    encoded
}

fn decode(bytes: &[u8]) -> Option<(u8, i64)> {
    if bytes.len() != 9 {
        return None;
    }
    Some((bytes[0], i64::from_be_bytes(bytes[1..].try_into().ok()?)))
}

fn failure(message: &str, stats: Stats) -> Failure {
    Failure { message: message.to_owned(), stats }
}

fn oracle_sums(model: &BTreeMap<u64, (u8, i64)>, groups: usize) -> Option<Vec<i64>> {
    let mut sums = vec![0_i64; groups];
    for (tenant, amount) in model.values() {
        let total = sums.get_mut(*tenant as usize)?;
        *total = total.checked_add(*amount)?;
    }
    Some(sums)
}

fn check_state(
    tree: &BTree,
    model: &BTreeMap<u64, (u8, i64)>,
    sums: &[i64],
    groups: usize,
    stats: &mut Stats,
    inject_model_fault: bool,
) -> Result<(), Failure> {
    let actual: Vec<_> = tree.entries();
    let expected: Vec<_> = model
        .iter()
        .map(|(id, (tenant, amount))| (key(*id), value(*tenant, *amount)))
        .collect();
    stats.oracle_row_checks = stats.oracle_row_checks.saturating_add(model.len());
    if actual != expected || tree.len() != model.len() {
        return Err(failure("R-RUST-06 B-tree rows differ from independent model", std::mem::take(stats)));
    }

    let mut expected_sums = oracle_sums(model, groups)
        .ok_or_else(|| failure("R-RUST-06 invalid or overflowing oracle", std::mem::take(stats)))?;
    if inject_model_fault && stats.steps == 1 {
        expected_sums[0] = expected_sums[0].saturating_add(1);
    }
    for tenant in 0..groups {
        stats.aggregate_checks = stats.aggregate_checks.saturating_add(1);
        if sums[tenant] != expected_sums[tenant] {
            return Err(failure("R-RUST-06 aggregate mismatch against full recomputation", std::mem::take(stats)));
        }
    }
    Ok(())
}

pub fn run(seed: u64, ops: usize, groups: usize, inject_model_fault: bool) -> Result<Report, Failure> {
    let mut stats = Stats::default();
    if !(100..=MAX_OPS).contains(&ops) || !(2..=64).contains(&groups) {
        return Err(failure("invalid bounded configuration", stats));
    }
    let mut tree = BTree::new(5).map_err(|_| failure("invalid B-tree configuration", Stats::default()))?;
    let mut model = BTreeMap::<u64, (u8, i64)>::new();
    let mut sums = vec![0_i64; groups];
    let mut state = seed;
    let mut initial = Vec::with_capacity(INITIAL_ROWS as usize);
    for id in 0..INITIAL_ROWS {
        let tenant = (next(&mut state) % groups as u64) as u8;
        let amount = (next(&mut state) % 999) as i64 - 499;
        initial.push((id, tenant, amount));
    }

    let build_started = Instant::now();
    for (id, tenant, amount) in &initial {
        tree.insert(key(*id), value(*tenant, *amount));
        sums[*tenant as usize] = sums[*tenant as usize]
            .checked_add(*amount)
            .ok_or_else(|| failure("aggregate overflow during build", Stats::default()))?;
    }
    let build_ns = build_started.elapsed().as_nanos().min(u64::MAX as u128) as u64;
    for (id, tenant, amount) in initial {
        model.insert(id, (tenant, amount));
    }
    check_state(&tree, &model, &sums, groups, &mut stats, false)?;
    stats.aggregate_checks = 0;

    let mut maintenance_samples = Vec::with_capacity(ops);
    let mut scanned_samples = Vec::with_capacity(ops.saturating_mul(groups));
    let mut indexed_samples = Vec::with_capacity(ops.saturating_mul(groups));
    for _ in 0..ops {
        let id = next(&mut state) % ID_LIMIT;
        if next(&mut state) % 3 == 2 {
            let started = Instant::now();
            let removed = tree.remove(&key(id));
            if let Some(encoded) = &removed {
                let (tenant, amount) = decode(encoded)
                    .ok_or_else(|| failure("invalid B-tree value", std::mem::take(&mut stats)))?;
                sums[tenant as usize] = sums[tenant as usize]
                    .checked_sub(amount)
                    .ok_or_else(|| failure("aggregate overflow during delete", std::mem::take(&mut stats)))?;
            }
            maintenance_samples.push(started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
            let expected = model.remove(&id).map(|(tenant, amount)| value(tenant, amount));
            if removed != expected {
                return Err(failure("R-RUST-06 delete return differs from independent model", stats));
            }
            if removed.is_some() { stats.deleted += 1; } else { stats.missing_deletes += 1; }
        } else {
            let tenant = (next(&mut state) % groups as u64) as u8;
            let amount = (next(&mut state) % 999) as i64 - 499;
            let started = Instant::now();
            let previous = tree.insert(key(id), value(tenant, amount));
            if let Some(encoded) = &previous {
                let (old_tenant, old_amount) = decode(encoded)
                    .ok_or_else(|| failure("invalid replaced B-tree value", std::mem::take(&mut stats)))?;
                sums[old_tenant as usize] = sums[old_tenant as usize]
                    .checked_sub(old_amount)
                    .ok_or_else(|| failure("aggregate overflow during update", std::mem::take(&mut stats)))?;
            }
            sums[tenant as usize] = sums[tenant as usize]
                .checked_add(amount)
                .ok_or_else(|| failure("aggregate overflow during insert", std::mem::take(&mut stats)))?;
            maintenance_samples.push(started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
            let expected = model.insert(id, (tenant, amount)).map(|(old_tenant, old_amount)| value(old_tenant, old_amount));
            if previous != expected {
                return Err(failure("R-RUST-06 upsert return differs from independent model", stats));
            }
            if previous.is_some() { stats.replaced += 1; } else { stats.inserted += 1; }
        }

        stats.steps += 1;
        check_state(&tree, &model, &sums, groups, &mut stats, inject_model_fault)?;
        let expected = oracle_sums(&model, groups)
            .ok_or_else(|| failure("R-RUST-06 invalid or overflowing oracle", std::mem::take(&mut stats)))?;
        for tenant in 0..groups {
            let started = Instant::now();
            let mut scanned_sum = 0_i64;
            for (_, encoded) in tree.entries() {
                let (row_tenant, amount) = decode(&encoded)
                    .ok_or_else(|| failure("invalid scanned B-tree value", std::mem::take(&mut stats)))?;
                if row_tenant as usize == tenant {
                    scanned_sum = scanned_sum.checked_add(amount)
                        .ok_or_else(|| failure("scan aggregate overflow", std::mem::take(&mut stats)))?;
                }
            }
            scanned_samples.push(started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
            if scanned_sum != expected[tenant] {
                return Err(failure("R-RUST-06 direct scan differs from independent model", stats));
            }

            let started = Instant::now();
            let indexed_sum = sums[tenant];
            indexed_samples.push(started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
            if indexed_sum != expected[tenant] {
                return Err(failure("R-RUST-06 maintained aggregate differs from independent model", stats));
            }
        }
    }

    Ok(Report {
        seed,
        steps: ops,
        groups,
        initial_rows: INITIAL_ROWS as usize,
        build_ns,
        stats,
        maintenance: btree_latency::summarize(maintenance_samples),
        scanned: btree_latency::summarize(scanned_samples),
        indexed: btree_latency::summarize(indexed_samples),
    })
}
