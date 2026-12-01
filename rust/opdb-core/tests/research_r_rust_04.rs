//! R-RUST-04: B-tree ordered-key model research probe.
#[path = "../../../research/rust/btree_model.rs"]
mod btree_model;
const SEED: u64 = 719;
const OPS: usize = 120;
const KEYS: usize = 31;
const SHA: &str = "0000000000000000000000000000000000000000";
const INJECT_MODEL_FAULT: bool = false;

#[test]
fn research_r_rust_04() {
    let outcome = btree_model::run(SEED, OPS, KEYS, INJECT_MODEL_FAULT);
    let (result, stats, error) = match &outcome {
        Ok(stats) => ("PASS", stats, "none"),
        Err(failure) => ("FAIL", &failure.stats, "MODEL_MISMATCH_OR_INVALID_CONFIG"),
    };
    println!(
        "{{\"hypothesis\":\"R-RUST-04\",\"engine\":\"rust\",\"result\":\"{result}\",\"commit\":\"{SHA}\",\"seed\":{SEED},\"config\":{{\"ops\":{OPS},\"keys\":{KEYS},\"inject_model_fault\":{INJECT_MODEL_FAULT}}},\"evidence\":{{\"steps\":{},\"puts\":{},\"point_checks\":{},\"range_checks\":{},\"full_checks\":{}}},\"error\":\"{error}\",\"command\":\"cargo test --offline --test research_r_rust_04 -- --nocapture\",\"limits\":\"in-memory B-tree only; independent BTreeMap oracle; R03 ordered-key and R10 model-correctness scope; no disk, SQL, concurrency, latency, or durability claim\"}}",
        stats.steps, stats.puts, stats.point_checks, stats.range_checks, stats.full_checks
    );
    if let Err(failure) = outcome {
        panic!("{}", failure.message);
    }
}
