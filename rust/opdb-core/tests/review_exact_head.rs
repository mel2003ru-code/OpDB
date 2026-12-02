//! Independently authored exact-head check of an alternate data size,
//! seed and batch count, with fresh SQLite and Rust files for every pair.
use std::path::PathBuf;
use std::process::Command;

#[test]
fn independent_15_paired_rounds_different_seed_and_batch() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../experiments/bench/task_082_btree_sqlite.py");
    let result = Command::new("python3")
        .arg(&path).arg("--binary").arg(env!("CARGO_BIN_EXE_task_082_btree"))
        .arg("--rounds").arg("15")
        .arg("--rows").arg("32")
        .arg("--batch").arg("8")
        .arg("--seed").arg("82022")
        .arg("--value-sizes").arg("16")
        .output().expect("independent TASK-082 run requires Python sqlite3");
    assert!(result.status.success(), "independent benchmark/model mismatch:\n{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr));
    let out = String::from_utf8(result.stdout).unwrap();
    assert!(out.starts_with("TASK_082_JSON="));
    assert_eq!(out.matches("\"workload\"").count(), 3);
    assert_eq!(out.matches("\"raw_ns\"").count(), 3);
    println!("TASK_082_REVIEW_JSON={}", out.trim_start_matches("TASK_082_JSON=").trim());
}
