#[path = "../../../research/rust/r03_index_lifecycle.rs"]
mod r03_index_lifecycle;

#[test]
fn exact_head_alternate_seed_and_dimensions_match_model() {
    let report = r03_index_lifecycle::run(0x72012026, 257, 9, false).unwrap();
    assert_eq!(report.queries, 257);
    assert_eq!(report.index_builds, 2);
    assert_eq!(report.index_drops, 1);
    assert_eq!(report.active_index_queries, 162);
    assert_eq!(report.scan_queries, 95);
    assert_eq!(report.upserts + report.deletes + report.noops, 257);
    assert!(report.oracle_row_checks > 0);
    println!("REVIEW_R03_LIFECYCLE={{\"seed\":{},\"tenants\":{},\"rows\":{},\"upserts\":{},\"deletes\":{},\"noops\":{},\"index_builds\":{},\"index_drops\":{},\"indexed_queries\":{},\"scan_queries\":{},\"oracle_row_checks\":{}}}",
        report.seed, report.tenants, report.final_rows, report.upserts, report.deletes, report.noops,
        report.index_builds, report.index_drops, report.active_index_queries, report.scan_queries, report.oracle_row_checks);
}

#[test]
fn exact_head_rejects_reference_fault_and_invalid_tenant_count() {
    let fault = r03_index_lifecycle::run(0x72012026, 8, 9, true).unwrap_err();
    assert!(fault.message.contains("differs from oracle"));
    let bounds = r03_index_lifecycle::run(1, 8, 33, false).unwrap_err();
    assert!(bounds.message.contains("workload bounds rejected"));
}
