use opdb_core::btree::BTree;
use std::collections::{BTreeMap, VecDeque};

const CACHE_CAPACITY: usize = 16;
const MAX_OPS: usize = 20_000;

#[derive(Debug)]
pub struct Failure { pub message: String, pub step: usize, pub checks: usize }

#[derive(Debug)]
pub struct Report {
    pub seed: u64,
    pub rows: usize,
    pub ops: usize,
    pub capacity: usize,
    pub fifo_hits: usize,
    pub fifo_misses: usize,
    pub lru_hits: usize,
    pub lru_misses: usize,
    pub btree_oracle_checks: usize,
    pub distinct_groups: usize,
}

#[derive(Default)]
struct Counts { hits: usize, misses: usize }

fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
    *state >> 32
}
fn key(id: usize) -> Vec<u8> { (id as u64).to_be_bytes().to_vec() }
fn value(id: usize) -> Vec<u8> { ((id as u64) ^ 0x5a5a_a5a5_2026_0401).to_be_bytes().to_vec() }
fn fail(message: &str, step: usize, checks: usize) -> Failure { Failure { message: message.to_owned(), step, checks } }

fn live_access(cache: &mut VecDeque<usize>, group: usize, lru: bool, counts: &mut Counts) {
    if let Some(position) = cache.iter().position(|stored| *stored == group) {
        counts.hits += 1;
        if lru {
            cache.remove(position);
            cache.push_back(group);
        }
        return;
    }
    counts.misses += 1;
    if cache.len() == CACHE_CAPACITY { cache.pop_front(); }
    cache.push_back(group);
}

// Deliberately separate vector-based reference pass; it never consults the live cache state.
fn reference_counts(trace: &[usize], lru: bool) -> Counts {
    let mut cache: Vec<usize> = Vec::with_capacity(CACHE_CAPACITY);
    let mut counts = Counts::default();
    for group in trace {
        if let Some(position) = cache.iter().position(|stored| stored == group) {
            counts.hits += 1;
            if lru {
                cache.remove(position);
                cache.push(*group);
            }
        } else {
            counts.misses += 1;
            if cache.len() == CACHE_CAPACITY { cache.remove(0); }
            cache.push(*group);
        }
    }
    counts
}

pub fn run(seed: u64, ops: usize, rows: usize, inject_model_fault: bool) -> Result<Report, Failure> {
    if !(1..=MAX_OPS).contains(&ops) || rows < 180 * 8 { return Err(fail("R-RUST-10 workload bounds rejected", 0, 0)); }
    let mut tree = BTree::new(4).map_err(|_| fail("invalid B-tree degree", 0, 0))?;
    let mut oracle = BTreeMap::new();
    for id in 0..rows {
        let k = key(id);
        let v = value(id);
        tree.insert(k.clone(), v.clone());
        oracle.insert(k, v);
    }

    let mut state = seed;
    let mut trace = Vec::with_capacity(ops);
    let mut checks = 0;
    let mut groups_seen = vec![false; 180];
    for step in 0..ops {
        let group = if step % 9 == 0 {
            (next(&mut state) % 180) as usize
        } else {
            ((step / 120) % 8) * 10 + (next(&mut state) % 11) as usize
        };
        let id = group * 8 + (next(&mut state) % 8) as usize;
        let actual = tree.get(&key(id)).map(ToOwned::to_owned);
        let expected = oracle.get(&key(id)).cloned();
        if actual != expected { return Err(fail("Rust B-tree lookup differs from independent map", step, checks)); }
        checks += 1;
        groups_seen[group] = true;
        trace.push(group);
    }

    let mut fifo = VecDeque::with_capacity(CACHE_CAPACITY);
    let mut lru = VecDeque::with_capacity(CACHE_CAPACITY);
    let mut fifo_live = Counts::default();
    let mut lru_live = Counts::default();
    for group in &trace {
        live_access(&mut fifo, *group, false, &mut fifo_live);
        live_access(&mut lru, *group, true, &mut lru_live);
        if fifo.len() > CACHE_CAPACITY || lru.len() > CACHE_CAPACITY {
            return Err(fail("synthetic cache exceeded fixed capacity", checks, checks));
        }
    }
    let fifo_ref = reference_counts(&trace, false);
    let mut lru_ref = reference_counts(&trace, true);
    if inject_model_fault { lru_ref.hits = lru_ref.hits.saturating_add(1); }
    if fifo_live.hits != fifo_ref.hits || fifo_live.misses != fifo_ref.misses
        || lru_live.hits != lru_ref.hits || lru_live.misses != lru_ref.misses {
        return Err(fail("live FIFO/LRU counts differ from independent reference pass", ops, checks));
    }
    Ok(Report { seed, rows, ops, capacity: CACHE_CAPACITY,
        fifo_hits: fifo_live.hits, fifo_misses: fifo_live.misses,
        lru_hits: lru_live.hits, lru_misses: lru_live.misses,
        btree_oracle_checks: checks, distinct_groups: groups_seen.into_iter().filter(|seen| *seen).count() })
}
