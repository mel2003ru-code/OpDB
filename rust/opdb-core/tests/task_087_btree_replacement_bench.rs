//! New durable update workload; TASK-082 tests remain unchanged.
use std::path::PathBuf;
use std::process::Command;

#[test]
fn fifteen_pairs_twenty_durable_replacements_two_payloads() {
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../experiments/bench/task_082_btree_sqlite.py");
    let result = Command::new("python3").arg(script)
        .arg("--binary").arg(env!("CARGO_BIN_EXE_task_082_btree"))
        .args(["--replacement","--rounds","15","--rows","180","--seed","87021",
               "--value-sizes","16","256"])
        .output().expect("Python sqlite3 required for TASK-087");
    assert!(result.status.success(), "TASK-087 benchmark failed:\n{}\n{}",
        String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
    let out = String::from_utf8(result.stdout).unwrap();
    assert!(out.starts_with("TASK_087_JSON="));
    assert_eq!(out.matches("\"workload\": \"replace\"").count(),2);
    assert_eq!(out.matches("\"pages_appended\"").count(),30);
    assert_eq!(out.matches("\"raw_call_ns\"").count(),60);
    println!("{}",out.trim());
}
