//! R-RUST-09: dynamic secondary-index lifecycle and query oracle.
#[path = "../../../research/rust/r03_index_lifecycle.rs"]
mod r03_index_lifecycle;

const SEED: u64 = 733;
const OPS: usize = 240;
const TENANTS: usize = 6;
const SHA: &str = "0000000000000000000000000000000000000000";
const INJECT_MODEL_FAULT: bool = false;

#[test]
fn research_r_rust_09() {
    let report = r03_index_lifecycle::run(SEED, OPS, TENANTS, INJECT_MODEL_FAULT)
        .unwrap_or_else(|failure| panic!("{} at step {} after {} oracle checks", failure.message, failure.step, failure.checks));
    println!("{{\"hypothesis\":\"R-RUST-09\",\"engine\":\"rust_btree\",\"result\":\"PASS\",\"commit\":\"{}\",\"seed\":{},\"config\":{{\"ops\":{},\"tenants\":{},\"initial_rows\":300,\"inject_model_fault\":{}}},\"evidence\":{{\"final_rows\":{},\"upserts\":{},\"deletes\":{},\"noops\":{},\"queries\":{},\"index_builds\":{},\"index_drops\":{},\"active_index_queries\":{},\"scan_queries\":{},\"oracle_row_checks\":{}}},\"limits\":\"test-only B-tree secondary index model; no optimizer, adaptive cutover, SQL, disk or production claim\"}}",
        SHA, report.seed, report.ops, report.tenants, INJECT_MODEL_FAULT,
        report.final_rows, report.upserts, report.deletes, report.noops, report.queries,
        report.index_builds, report.index_drops, report.active_index_queries, report.scan_queries, report.oracle_row_checks);
    assert_eq!(report.queries, OPS);
    assert_eq!(report.index_builds, 2);
    assert_eq!(report.index_drops, 1);
    assert_eq!(report.upserts + report.deletes + report.noops, OPS);
    assert!(report.active_index_queries > 0);
    assert!(report.scan_queries > 0);
}

#[test]
fn research_r_rust_09_rejects_reference_fault() {
    let failure = r03_index_lifecycle::run(SEED, 8, TENANTS, true).expect_err("reference fault must fail");
    assert!(failure.message.contains("differs from oracle"));
    let bounds = r03_index_lifecycle::run(SEED, 8, 33, false).expect_err("invalid tenant count must fail");
    assert!(bounds.message.contains("workload bounds rejected"));
}
