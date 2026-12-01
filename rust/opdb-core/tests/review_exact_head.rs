#[path = "../../../research/rust/r02_lsm_bytes.rs"]
mod r02_lsm_bytes;
use std::env;
use std::path::PathBuf;

#[test]
fn independent_r02_seed_preserves_state_and_byte_accounting() {
    let dir = env::temp_dir().join(format!("opdb-r02-review-{}", std::process::id()));
    let report = r02_lsm_bytes::run(0x88_20_26, 1300, 257, 31, false, PathBuf::from(dir)).unwrap();
    assert_eq!(report.rows, 1300);
    assert_eq!(report.hot_keys, 31);
    assert_eq!(report.updates_per_round, 257);
    assert_eq!(report.successful_updates, 514);
    assert_eq!(report.oracle_checks, 7);
    assert_eq!(report.submitted_key_value_bytes, 32_652);
    assert_eq!(report.logical_write_bytes, report.wal_record_bytes + report.first_flush_sst_bytes + report.second_flush_sst_bytes + report.compaction_output_sst_bytes);
    assert!(report.compaction_input_sst_bytes >= report.compaction_output_sst_bytes);
}

#[test]
fn independent_r02_control_rejects_reference_fault_and_invalid_bounds() {
    assert!(r02_lsm_bytes::run(7, 100, 1, 65, false, env::temp_dir().join("opdb-r02-review-bad")).is_err());
    let dir = env::temp_dir().join(format!("opdb-r02-review-fault-{}", std::process::id()));
    let failure = r02_lsm_bytes::run(0x88_20_26, 1300, 257, 31, true, PathBuf::from(dir)).unwrap_err();
    assert!(failure.contains("oracle mismatch"));
}
