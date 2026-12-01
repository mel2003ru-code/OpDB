use std::collections::BTreeMap;
#[path = "../../../research/rust/btree_latency.rs"]
mod btree_latency;
#[path = "../../../research/rust/r01_aggregate.rs"]
mod r01_aggregate;

#[test]
fn independent_r01_seed_and_workload_match_full_oracle() {
    let report = r01_aggregate::run(0x71A5_2026, 257, 11, false).unwrap();
    assert_eq!(report.steps, 257);
    assert_eq!(report.stats.aggregate_checks, 257 * 11);
    assert_eq!(report.scanned.count, 257 * 11);
    assert_eq!(report.indexed.count, 257 * 11);
    assert_eq!(report.maintenance.count, 257);
    assert_eq!(report.stats.inserted + report.stats.replaced + report.stats.deleted + report.stats.missing_deletes, 257);
    assert!(report.stats.oracle_row_checks >= 150 * 257);
}

#[test]
fn independent_r01_probe_rejects_bad_group_bound_and_model_fault() {
    assert!(r01_aggregate::run(9, 100, 1, false).is_err());
    let fault = r01_aggregate::run(0x71A5_2026, 257, 11, true).unwrap_err();
    assert!(fault.message.contains("aggregate mismatch"));
    assert_eq!(fault.stats.aggregate_checks, 1);
}