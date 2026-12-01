use opdb_core::btree::BTree;
use std::collections::BTreeMap;

#[path = "../../../research/rust/btree_latency.rs"]
mod btree_latency;
#[path = "../../../research/rust/r01_aggregate.rs"]
mod r01_aggregate;

#[test]
fn rust_r01_mutations_keep_incremental_sums_equal_to_full_model() {
    let report = r01_aggregate::run(0xA01, 120, 8, false).unwrap();
    assert_eq!(report.steps, 120);
    assert_eq!(report.stats.aggregate_checks, 960);
    assert_eq!(report.scanned.count, 960);
    assert_eq!(report.indexed.count, 960);
    assert_eq!(report.maintenance.count, 120);
    assert_eq!(report.stats.inserted + report.stats.replaced + report.stats.deleted + report.stats.missing_deletes, 120);
    assert!(report.stats.oracle_row_checks > 20 * report.steps);
    assert!(report.build_ns > 0);
}

#[test]
fn rust_r01_rejects_deliberately_corrupted_oracle() {
    let failure = r01_aggregate::run(0xBADC_0FFE, 120, 8, true).unwrap_err();
    assert!(failure.message.contains("R-RUST-06 aggregate mismatch"), "{failure:?}");
    assert_eq!(failure.stats.aggregate_checks, 1);
}

#[test]
fn btree_public_api_exposes_required_insert_remove_and_scan() {
    let mut tree = BTree::new(2).unwrap();
    let mut model = BTreeMap::new();
    assert_eq!(tree.insert(vec![1], vec![2]), model.insert(vec![1], vec![2]));
    assert_eq!(tree.remove(&[1]), model.remove(&[1][..]));
    assert_eq!(tree.entries(), Vec::<(Vec<u8>, Vec<u8>)>::new());
}
