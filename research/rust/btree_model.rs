use opdb_core::btree::BTree;
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub struct Stats {
    pub steps: usize,
    pub puts: usize,
    pub point_checks: usize,
    pub range_checks: usize,
    pub full_checks: usize,
}

#[derive(Debug)]
pub struct Failure {
    pub message: String,
    pub stats: Stats,
}

fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
    *state >> 32
}

fn expected_range(
    model: &BTreeMap<Vec<u8>, Vec<u8>>,
    lower: Option<&[u8]>,
    upper: Option<&[u8]>,
) -> Vec<(Vec<u8>, Vec<u8>)> {
    if matches!((lower, upper), (Some(low), Some(high)) if low > high) {
        return Vec::new();
    }
    model.iter()
        .filter(|(key, _)| lower.is_none_or(|bound| key.as_slice() >= bound))
        .filter(|(key, _)| upper.is_none_or(|bound| key.as_slice() <= bound))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

pub fn run(seed: u64, ops: usize, keys: usize, inject_model_fault: bool) -> Result<Stats, Failure> {
    if ops == 0 || keys < 2 {
        return Err(Failure { message: "invalid configuration".into(), stats: Stats::default() });
    }
    let mut tree = BTree::new(4).map_err(|_| Failure {
        message: "invalid B-tree configuration".into(), stats: Stats::default(),
    })?;
    let pool: Vec<Vec<u8>> = (0..keys).map(|i| {
        if i == 0 { Vec::new() } else {
            let mut key = vec![(i % 7) as u8];
            key.extend_from_slice(&(i as u64).to_be_bytes());
            key
        }
    }).collect();
    let mut model = BTreeMap::new();
    let mut state = seed;
    let mut stats = Stats::default();

    for step in 0..ops {
        match next(&mut state) % 4 {
            0 | 1 => {
                let key = pool[(next(&mut state) as usize) % keys].clone();
                let len = (next(&mut state) % 33) as usize;
                let value: Vec<u8> = (0..len).map(|_| next(&mut state) as u8).collect();
                let expected_old = model.insert(key.clone(), value.clone());
                let actual_old = tree.insert(key, value);
                if actual_old != expected_old {
                    return Err(Failure { message: format!("R-RUST-04 replacement mismatch seed {seed} step {step}"), stats });
                }
                stats.puts += 1;
            }
            2 => {
                let key = if next(&mut state) % 8 == 0 {
                    b"absent-key".to_vec()
                } else { pool[(next(&mut state) as usize) % keys].clone() };
                if tree.get(&key) != model.get(&key).map(Vec::as_slice) {
                    return Err(Failure { message: format!("R-RUST-04 point mismatch seed {seed} step {step}"), stats });
                }
                stats.point_checks += 1;
            }
            _ => {
                let lower = if next(&mut state) % 5 == 0 { None } else { Some(pool[(next(&mut state) as usize) % keys].as_slice()) };
                let upper = if next(&mut state) % 5 == 0 { None } else { Some(pool[(next(&mut state) as usize) % keys].as_slice()) };
                if tree.range(lower, upper) != expected_range(&model, lower, upper) {
                    return Err(Failure { message: format!("R-RUST-04 range mismatch seed {seed} step {step}"), stats });
                }
                stats.range_checks += 1;
            }
        }
        if inject_model_fault && step == ops / 2 {
            model.insert(b"__model_fault_only__".to_vec(), vec![0xFA]);
        }
        if tree.entries() != model.iter().map(|(k, v)| (k.clone(), v.clone())).collect::<Vec<_>>() {
            return Err(Failure { message: format!("R-RUST-04 model mismatch seed {seed} step {step}"), stats });
        }
        stats.full_checks += 1;
        stats.steps = step + 1;
    }
    Ok(stats)
}
