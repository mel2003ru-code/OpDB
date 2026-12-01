use opdb_core::btree::BTree;
use std::collections::BTreeMap;
use std::time::Instant;

#[derive(Debug, Default)]
pub struct Distribution {
    pub count: usize,
    pub min_ns: u64,
    pub p50_ns: u64,
    pub p95_ns: u64,
    pub p99_ns: u64,
    pub max_ns: u64,
    pub total_ns: u64,
}

#[derive(Debug)]
pub struct Report {
    pub seed: u64,
    pub keys: usize,
    pub ops: usize,
    pub degree: usize,
    pub build_ns: u64,
    pub point: Distribution,
    pub range: Distribution,
    pub verified_checks: usize,
}

pub fn summarize(mut samples: Vec<u64>) -> Distribution {
    assert!(!samples.is_empty());
    samples.sort_unstable();
    let nearest_rank = |percent: usize| {
        let rank = (percent * samples.len() + 99) / 100;
        samples[rank.saturating_sub(1).min(samples.len() - 1)]
    };
    Distribution {
        count: samples.len(),
        min_ns: samples[0],
        p50_ns: nearest_rank(50),
        p95_ns: nearest_rank(95),
        p99_ns: nearest_rank(99),
        max_ns: *samples.last().unwrap(),
        total_ns: samples.iter().copied().fold(0, u64::saturating_add),
    }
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

pub fn run(seed: u64, keys: usize, ops: usize, degree: usize) -> Report {
    assert!(keys >= 2 && ops > 0);
    let mut tree = BTree::new(degree).expect("valid B-tree degree");
    let mut rows = Vec::with_capacity(keys);
    for i in 0..keys {
        let mut key = Vec::new();
        if i > 0 {
            key.push((i % 13) as u8);
            key.extend_from_slice(&(i as u64).to_be_bytes());
        }
        let value = (i as u64).to_be_bytes().to_vec();
        rows.push((key, value));
    }
    let build_started = Instant::now();
    for (key, value) in &rows {
        tree.insert(key.clone(), value.clone());
    }
    let build_ns = build_started.elapsed().as_nanos().min(u64::MAX as u128) as u64;
    let model: BTreeMap<_, _> = rows.iter().cloned().collect();
    let pool: Vec<_> = rows.into_iter().map(|(key, _)| key).collect();
    assert_eq!(tree.entries(), model.iter().map(|(k, v)| (k.clone(), v.clone())).collect::<Vec<_>>());

    let mut state = seed;
    let mut points = Vec::with_capacity(ops);
    let mut ranges = Vec::with_capacity(ops);
    for i in 0..ops {
        let key = if next(&mut state) % 8 == 0 {
            let mut absent = vec![255];
            absent.extend_from_slice(&(i as u64).to_be_bytes());
            absent
        } else {
            pool[(next(&mut state) as usize) % keys].clone()
        };
        let expected = model.get(&key).cloned();
        points.push((key, expected));

        let lower = if next(&mut state) % 5 == 0 { None } else { Some(pool[(next(&mut state) as usize) % keys].clone()) };
        let upper = if next(&mut state) % 5 == 0 { None } else { Some(pool[(next(&mut state) as usize) % keys].clone()) };
        let expected = expected_range(&model, lower.as_deref(), upper.as_deref());
        ranges.push((lower, upper, expected));
    }

    let mut point_samples = Vec::with_capacity(ops);
    for (key, expected) in points {
        let started = Instant::now();
        let actual = tree.get(&key);
        let elapsed = started.elapsed().as_nanos().min(u64::MAX as u128) as u64;
        assert_eq!(actual, expected.as_deref(), "point-read oracle mismatch");
        point_samples.push(elapsed);
    }

    let mut range_samples = Vec::with_capacity(ops);
    for (lower, upper, expected) in ranges {
        let started = Instant::now();
        let actual = tree.range(lower.as_deref(), upper.as_deref());
        let elapsed = started.elapsed().as_nanos().min(u64::MAX as u128) as u64;
        assert_eq!(actual, expected, "range-read oracle mismatch");
        range_samples.push(elapsed);
    }

    Report {
        seed, keys, ops, degree, build_ns,
        point: summarize(point_samples),
        range: summarize(range_samples),
        verified_checks: ops.saturating_mul(2),
    }
}
