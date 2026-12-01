#[path = "../../../research/rust/btree_latency.rs"]
mod btree_latency;
#[path = "../../../research/rust/r03_index_cost.rs"]
mod r03_index_cost;

#[test]
fn exact_head_alternate_seed_and_dimensions_match_oracles() {
    let report = r03_index_cost::run(0x71102026, 257, 47, false).unwrap();
    assert_eq!(report.rows, 47 * 16);
    assert_eq!(report.verified_point, 257);
    assert_eq!(report.verified_range, 257);
    assert_eq!(report.mutations, 64);
    assert_eq!(report.verified_mutations, 64);
    assert_eq!(report.oracle_row_checks, 47 * 16 * 64);
    println!("REVIEW_R03_JSON={{\"seed\":{},\"rows\":{},\"ops\":{},\"mutations\":{},\"point_indexed_p50_ns\":{},\"point_scan_p50_ns\":{},\"range_indexed_p50_ns\":{},\"range_scan_p50_ns\":{},\"update_indexed_p50_ns\":{},\"update_scan_p50_ns\":{},\"oracle_row_checks\":{}}}",
        report.seed, report.rows, report.ops, report.mutations,
        report.indexed_point.p50_ns, report.scan_point.p50_ns,
        report.indexed_range.p50_ns, report.scan_range.p50_ns,
        report.indexed_update.p50_ns, report.scan_update.p50_ns,
        report.oracle_row_checks);
}

#[test]
fn exact_head_rejects_scan_reference_fault_and_invalid_bounds() {
    let fault = r03_index_cost::run(0x71102026, 17, 47, true).unwrap_err();
    assert!(fault.message.contains("linear scan differs from independent oracle"));
    let bounds = r03_index_cost::run(1, 0, 47, false).unwrap_err();
    assert!(bounds.message.contains("workload bounds rejected"));
}
