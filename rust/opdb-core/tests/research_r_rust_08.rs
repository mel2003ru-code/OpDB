//! R-RUST-08: B-tree lookup/range index cost versus linear scan.
#[path = "../../../research/rust/btree_latency.rs"]
mod btree_latency;
#[path = "../../../research/rust/r03_index_cost.rs"]
mod r03_index_cost;

const SEED: u64 = 733;
const OPS: usize = 512;
const KEY_GROUPS: usize = 31;
const SHA: &str = "0000000000000000000000000000000000000000";
const INJECT_MODEL_FAULT: bool = false;

#[test]
fn research_r_rust_08() {
    let report = r03_index_cost::run(SEED, OPS, KEY_GROUPS, INJECT_MODEL_FAULT)
        .unwrap_or_else(|failure| panic!("{} (checks={})", failure.message, failure.checks));
    println!("{{\"hypothesis\":\"R-RUST-08\",\"engine\":\"rust_btree\",\"result\":\"PASS\",\"commit\":\"{}\",\"seed\":{},\"config\":{{\"ops\":{},\"key_groups\":{},\"rows\":{},\"mutations\":{},\"inject_model_fault\":{}}},\"build_ns\":{},\"indexed_point_p50_ns\":{},\"indexed_point_p95_ns\":{},\"indexed_point_p99_ns\":{},\"scan_point_p50_ns\":{},\"scan_point_p95_ns\":{},\"scan_point_p99_ns\":{},\"indexed_range_p50_ns\":{},\"indexed_range_p95_ns\":{},\"indexed_range_p99_ns\":{},\"scan_range_p50_ns\":{},\"scan_range_p95_ns\":{},\"scan_range_p99_ns\":{},\"indexed_update_p50_ns\":{},\"indexed_update_p95_ns\":{},\"indexed_update_p99_ns\":{},\"scan_update_p50_ns\":{},\"scan_update_p95_ns\":{},\"scan_update_p99_ns\":{},\"evidence\":{{\"verified_point\":{},\"verified_range\":{},\"verified_mutations\":{},\"oracle_row_checks\":{},\"scanned_rows\":{}}},\"os\":\"{}\",\"arch\":\"{}\",\"limits\":\"single bounded in-memory run; B-tree primary-key operations versus vector scan; timings observational; no adaptive selector, secondary index, native Lens, SQLite, disk or production claim\"}}",
        SHA, report.seed, report.ops, KEY_GROUPS, report.rows, report.mutations, INJECT_MODEL_FAULT,
        report.build_ns,
        report.indexed_point.p50_ns, report.indexed_point.p95_ns, report.indexed_point.p99_ns,
        report.scan_point.p50_ns, report.scan_point.p95_ns, report.scan_point.p99_ns,
        report.indexed_range.p50_ns, report.indexed_range.p95_ns, report.indexed_range.p99_ns,
        report.scan_range.p50_ns, report.scan_range.p95_ns, report.scan_range.p99_ns,
        report.indexed_update.p50_ns, report.indexed_update.p95_ns, report.indexed_update.p99_ns,
        report.scan_update.p50_ns, report.scan_update.p95_ns, report.scan_update.p99_ns,
        report.verified_point, report.verified_range, report.verified_mutations, report.oracle_row_checks, report.scanned_rows,
        std::env::consts::OS, std::env::consts::ARCH);
    assert_eq!(report.verified_point, OPS);
    assert_eq!(report.verified_range, OPS);
    assert_eq!(report.verified_mutations, (OPS / 4).max(1));
    assert_eq!(report.oracle_row_checks, report.rows * report.mutations);
}

#[test]
fn research_r_rust_08_rejects_model_fault() {
    let failure = r03_index_cost::run(SEED, 8, KEY_GROUPS, true)
        .expect_err("deliberate oracle fault must be rejected");
    assert!(failure.message.contains("linear scan differs from independent oracle"));
}
