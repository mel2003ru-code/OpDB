//! Independently authored exact-head reproduction of the primary full
//! 15-pair data cells and a distinct reviewer seed, without modifying PR.
use std::path::PathBuf;
use std::process::Command;

fn run(args: &[&str], prefix: &str, workloads: usize) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../experiments/bench/task_082_btree_sqlite.py");
    let result = Command::new("python3")
        .arg(&path).arg("--binary").arg(env!("CARGO_BIN_EXE_task_082_btree"))
        .args(args).output().expect("Python sqlite3 required for benchmark");
    assert!(result.status.success(), "TASK-082 independent run failed:\n{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr));
    let out = String::from_utf8(result.stdout).unwrap();
    assert!(out.starts_with("TASK_082_JSON="));
    assert_eq!(out.matches("\"workload\"").count(), workloads);
    assert_eq!(out.matches("\"raw_ns\"").count(), workloads);
    println!("{}={}", prefix, out.trim_start_matches("TASK_082_JSON=").trim());
}

#[test]
fn independent_reproduction_of_all_primary_cells_and_different_seed() {
    run(&["--rounds","15","--rows","48","--batch","12",
          "--seed","82021","--value-sizes","16","256"],
        "TASK_082_OFFICIAL_JSON", 6);
    run(&["--rounds","15","--rows","32","--batch","8",
          "--seed","82022","--value-sizes","16"],
        "TASK_082_REVIEW_JSON", 3);
}
