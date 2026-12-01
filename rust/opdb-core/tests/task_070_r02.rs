use std::path::PathBuf;
#[path = "../../../research/rust/r02_lsm_bytes.rs"]
mod r02_lsm_bytes;

fn temp_dir(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!("opdb-r02-contract-{}-{label}", std::process::id()))
}

#[test]
fn rust_r02_accounts_bounded_logical_writes_against_independent_model() {
    let report = r02_lsm_bytes::run(0x7020_26, 1100, 180, 64, false, temp_dir("positive")).unwrap();
    assert_eq!(report.rows, 1100);
    assert_eq!(report.updates_per_round, 180);
    assert_eq!(report.hot_keys, 64);
    assert_eq!(report.successful_updates, 360);
    assert_eq!(report.oracle_checks, 7);
    assert_eq!(report.submitted_key_value_bytes, 26_280);
    assert_eq!(report.logical_write_bytes, report.wal_record_bytes + report.first_flush_sst_bytes + report.second_flush_sst_bytes + report.compaction_output_sst_bytes);
    assert_eq!(report.write_amplification_x100, report.logical_write_bytes.saturating_mul(100) / report.submitted_key_value_bytes);
    assert!(report.submitted_key_value_bytes > 0);
    assert!(report.wal_record_bytes > 0);
    assert!(report.first_flush_sst_bytes > 0);
    assert!(report.second_flush_sst_bytes > 0);
    assert!(report.compaction_input_sst_bytes >= report.compaction_output_sst_bytes);
    assert!(report.logical_write_bytes >= report.wal_record_bytes + report.first_flush_sst_bytes + report.second_flush_sst_bytes + report.compaction_output_sst_bytes);
    assert!(report.write_amplification_x100 > 0);
}

#[test]
fn rust_r02_rejects_bad_bounds_and_corrupted_reference_state() {
    assert!(r02_lsm_bytes::run(1, 0, 100, 64, false, temp_dir("bad-bound")).is_err());
    let failure = r02_lsm_bytes::run(0x7020_26, 1100, 180, 64, true, temp_dir("fault")).unwrap_err();
    assert!(failure.contains("oracle mismatch"), "{failure}");
}
