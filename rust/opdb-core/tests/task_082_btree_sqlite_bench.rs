//! This test runs the real TASK-082 paired benchmark as part of Rust CI.
//! A failed independent oracle comparison, durability setting or missing
//! environment fails the task. Results are not fabricated on skip.
use std::path::PathBuf;
use std::process::Command;

#[test]
fn fifteen_fresh_paired_btree_sqlite_samples_per_workload_and_value_size() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../experiments/bench/task_082_btree_sqlite.py");
    assert!(root.exists(), "benchmark script must be installed");
    let output = Command::new("python3")
        .arg(&root)
        .arg("--binary").arg(env!("CARGO_BIN_EXE_task_082_btree"))
        .arg("--rounds").arg("15")
        .arg("--rows").arg("48")
        .arg("--batch").arg("12")
        .arg("--seed").arg("82021")
        .output().expect("Python 3 with sqlite3 is required for TASK-082");
    assert!(output.status.success(),
        "TASK-082 benchmark failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("TASK_082_JSON="), "missing raw benchmark output");
    // Run with --nocapture to expose every raw sample for external audit.
    println!("{stdout}");
}
