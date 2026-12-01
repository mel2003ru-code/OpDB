#[path = "../../../research/rust/r02_lsm_bytes.rs"]
mod r02_lsm_bytes;
use std::env;
use std::path::PathBuf;

const SEED: u64 = 719;
const ROWS: usize = 1100;
const UPDATES: usize = 360 / 2;
const HOT_KEYS: usize = 64;
const SHA: &str = "0000000000000000000000000000000000000000";

#[test]
fn research_r_rust_07() {
    let dir = env::temp_dir().join(format!("opdb-r02-template-{}-{}", std::process::id(), SEED));
    let report = r02_lsm_bytes::run(SEED, ROWS, UPDATES, HOT_KEYS, false, PathBuf::from(dir)).unwrap();
    println!("{{\"hypothesis\":\"R-RUST-07\",\"engine\":\"rust_lsm\",\"result\":\"PASS\",\"commit\":\"{}\",\"seed\":{},\"rows\":{},\"hot_keys\":{},\"updates_per_round\":{},\"successful_updates\":{},\"oracle_checks\":{},\"submitted_key_value_bytes\":{},\"wal_record_bytes\":{},\"first_flush_sst_bytes\":{},\"second_flush_sst_bytes\":{},\"compaction_input_sst_bytes\":{},\"compaction_output_sst_bytes\":{},\"logical_write_bytes\":{},\"write_amplification_x100\":{},\"os\":\"{}\",\"arch\":\"{}\",\"limits\":\"logical file accounting only; excludes manifest and WAL headers; no physical I/O, SQLite or production comparison\"}}",
        SHA, report.seed, report.rows, report.hot_keys, report.updates_per_round, report.successful_updates, report.oracle_checks,
        report.submitted_key_value_bytes, report.wal_record_bytes, report.first_flush_sst_bytes,
        report.second_flush_sst_bytes, report.compaction_input_sst_bytes, report.compaction_output_sst_bytes,
        report.logical_write_bytes, report.write_amplification_x100, env::consts::OS, env::consts::ARCH);
    assert_eq!(report.oracle_checks, 7);
    assert_eq!(report.successful_updates, UPDATES * 2);
}
