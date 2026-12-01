//! R-RUST-10: test-only FIFO/LRU eviction models driven by real B-tree lookups.
#[path = "../../../research/rust/r04_cache_trace.rs"]
mod r04_cache_trace;

const SEED: u64 = 733;
const OPS: usize = 1500;
const KEY_GROUPS: usize = 64;
const ROWS: usize = KEY_GROUPS * 32;
const SHA: &str = "0000000000000000000000000000000000000000";
const INJECT_MODEL_FAULT: bool = false;

#[test]
fn research_r_rust_10() {
    let report = r04_cache_trace::run(SEED, OPS, ROWS, INJECT_MODEL_FAULT)
        .unwrap_or_else(|failure| panic!("{} at access {} after {} B-tree checks", failure.message, failure.step, failure.checks));
    println!("{{\"hypothesis\":\"R-RUST-10\",\"engine\":\"rust_btree_with_test_cache_model\",\"result\":\"PASS\",\"commit\":\"{}\",\"seed\":{},\"config\":{{\"ops\":{},\"key_groups\":{},\"rows\":{},\"capacity\":{},\"inject_model_fault\":{}}},\"evidence\":{{\"fifo_hits\":{},\"fifo_misses\":{},\"lru_hits\":{},\"lru_misses\":{},\"btree_oracle_checks\":{},\"distinct_synthetic_groups\":{}}},\"limits\":\"B-tree lookup results are oracle-checked; FIFO/LRU cache is a test-only model over groups of eight adjacent keys, not real page IDs or engine eviction, no RAM/I/O metric or production claim\"}}",
        SHA, report.seed, report.ops, KEY_GROUPS, report.rows, report.capacity, INJECT_MODEL_FAULT,
        report.fifo_hits, report.fifo_misses, report.lru_hits, report.lru_misses,
        report.btree_oracle_checks, report.distinct_groups);
    assert_eq!(report.fifo_hits + report.fifo_misses, OPS);
    assert_eq!(report.lru_hits + report.lru_misses, OPS);
    assert_eq!(report.btree_oracle_checks, OPS);
    assert!(report.distinct_groups > 16);
}

#[test]
fn research_r_rust_10_rejects_reference_fault_and_invalid_bounds() {
    let fault = r04_cache_trace::run(SEED, 64, ROWS, true).expect_err("reference fault must fail");
    assert!(fault.message.contains("differ from independent reference pass"));
    let bounds = r04_cache_trace::run(SEED, 8, 8, false).expect_err("invalid row count must fail");
    assert!(bounds.message.contains("workload bounds rejected"));
}
