#[path = "../../../research/rust/r04_cache_trace.rs"]
mod r04_cache_trace;

#[test]
fn exact_head_alternate_seed_and_dimensions_match_cache_oracles() {
    let report = r04_cache_trace::run(0x73012026, 997, 2200, false).unwrap();
    assert_eq!(report.ops, 997);
    assert_eq!(report.rows, 2200);
    assert_eq!(report.capacity, 16);
    assert_eq!(report.fifo_hits + report.fifo_misses, 997);
    assert_eq!(report.lru_hits + report.lru_misses, 997);
    assert_eq!(report.btree_oracle_checks, 997);
    assert!(report.distinct_groups > 16);
    println!("REVIEW_R04_JSON={{\"seed\":{},\"rows\":{},\"ops\":{},\"capacity\":{},\"fifo_hits\":{},\"fifo_misses\":{},\"lru_hits\":{},\"lru_misses\":{},\"btree_oracle_checks\":{},\"distinct_groups\":{}}}",
        report.seed, report.rows, report.ops, report.capacity, report.fifo_hits, report.fifo_misses,
        report.lru_hits, report.lru_misses, report.btree_oracle_checks, report.distinct_groups);
}

#[test]
fn exact_head_rejects_reference_fault_and_invalid_bounds() {
    let fault = r04_cache_trace::run(0x73012026, 64, 2200, true).unwrap_err();
    assert!(fault.message.contains("differ from independent reference pass"));
    let bounds = r04_cache_trace::run(0x73012026, 64, 8, false).unwrap_err();
    assert!(bounds.message.contains("workload bounds rejected"));
}
