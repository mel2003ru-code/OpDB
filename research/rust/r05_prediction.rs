//! R-RUST-11: bounded synthetic prediction admission across workload phases.
use std::collections::{BTreeMap, VecDeque};

const RECENT_WINDOW: usize = 32;
const MIN_HISTORY: usize = 8;
const MAX_OPS: usize = 20_000;

#[derive(Debug)]
pub struct Failure { pub message: String, pub step: usize, pub checks: usize }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Counts { attempted: usize, admitted: usize, rejected: usize, wrong_predictions: usize }

#[derive(Debug)]
pub struct Report {
    pub seed: u64,
    pub ops: usize,
    pub key_groups: usize,
    pub attempted: usize,
    pub admitted: usize,
    pub rejected: usize,
    pub wrong_predictions: usize,
    pub decision_checks: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Decision { dominant: usize, confidence_numerator: usize, confidence_denominator: usize, allowed: bool }

fn fail(message: &str, step: usize, checks: usize) -> Failure {
    Failure { message: message.to_owned(), step, checks }
}

fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
    *state >> 32
}

fn events(seed: u64, ops: usize, key_groups: usize) -> Vec<usize> {
    let phase_ops = ops / 2;
    let mut state = seed;
    (0..ops).map(|step| {
        if step < phase_ops {
            ((step / 80) * 17) % key_groups
        } else {
            (next(&mut state) as usize) % key_groups
        }
    }).collect()
}

fn live_decision(recent: &VecDeque<usize>) -> Option<Decision> {
    if recent.len() < MIN_HISTORY { return None; }
    let mut frequencies = BTreeMap::<usize, usize>::new();
    for event in recent { *frequencies.entry(*event).or_default() += 1; }
    let (dominant, count) = frequencies.into_iter()
        .max_by(|(ka, ca), (kb, cb)| ca.cmp(cb).then_with(|| kb.cmp(ka)))?;
    let allowed = count * 5 >= recent.len() * 4 && count * 11 > recent.len() * 8;
    Some(Decision { dominant, confidence_numerator: count, confidence_denominator: recent.len(), allowed })
}

// Independent reference: recompute each prefix using slice scans, with no BTreeMap or live state.
fn reference_decision(history: &[usize]) -> Option<Decision> {
    if history.len() < MIN_HISTORY { return None; }
    let mut dominant = None;
    let mut best_count = 0;
    for candidate in history {
        let count = history.iter().filter(|seen| *seen == candidate).count();
        if count > best_count || (count == best_count && dominant.map_or(true, |current| *candidate < current)) {
            dominant = Some(*candidate);
            best_count = count;
        }
    }
    let dominant = dominant?;
    let allowed = best_count * 5 >= history.len() * 4 && best_count * 11 > history.len() * 8;
    Some(Decision { dominant, confidence_numerator: best_count, confidence_denominator: history.len(), allowed })
}

fn record(counts: &mut Counts, decision: Option<Decision>, target: usize) {
    if let Some(decision) = decision {
        counts.attempted += 1;
        if decision.allowed {
            counts.admitted += 1;
            if decision.dominant != target { counts.wrong_predictions += 1; }
        } else {
            counts.rejected += 1;
        }
    }
}

pub fn run(seed: u64, ops: usize, key_groups: usize, inject_model_fault: bool) -> Result<Report, Failure> {
    if !(100..=MAX_OPS).contains(&ops) || !(8..=64).contains(&key_groups) {
        return Err(fail("R-RUST-11 workload bounds rejected", 0, 0));
    }
    let trace = events(seed, ops, key_groups);
    let mut recent = VecDeque::with_capacity(RECENT_WINDOW);
    let mut live = Counts::default();
    let mut reference = Counts::default();
    let mut checks = 0;
    for (step, target) in trace.iter().enumerate() {
        let current = live_decision(&recent);
        let start = step.saturating_sub(RECENT_WINDOW);
        let expected = reference_decision(&trace[start..step]);
        if current != expected { return Err(fail("live prediction differs from independent prefix oracle", step, checks)); }
        record(&mut live, current, *target);
        record(&mut reference, expected, *target);
        checks += 1;
        if let Some(decision) = current {
            if decision.allowed {
                if decision.confidence_numerator * 5 < decision.confidence_denominator * 4
                    || decision.confidence_numerator * 11 <= decision.confidence_denominator * 8 {
                    return Err(fail("guard admitted low-confidence or non-positive modeled gain", step, checks));
                }
            }
        }
        recent.push_back(*target);
        if recent.len() > RECENT_WINDOW { recent.pop_front(); }
    }
    if inject_model_fault { reference.wrong_predictions = reference.wrong_predictions.saturating_add(1); }
    if live != reference { return Err(fail("live prediction counters differ from independent reference", ops, checks)); }
    if live.admitted == 0 || live.rejected == 0 { return Err(fail("synthetic trace did not exercise both admission branches", ops, checks)); }
    Ok(Report { seed, ops, key_groups, attempted: live.attempted, admitted: live.admitted,
        rejected: live.rejected, wrong_predictions: live.wrong_predictions, decision_checks: checks })
}
