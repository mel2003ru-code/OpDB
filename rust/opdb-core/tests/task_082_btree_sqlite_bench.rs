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


/// Rebuild the native contender with optimizations and rerun the exact TASK-082
/// oracle, workload, seed, SQLite settings and 15 paired trials. This is a
/// separate measurement, not a rewrite or deletion of the historical debug data.
#[cfg(unix)]
#[test]
fn task_084_release_profile_fifteen_paired_btree_sqlite_measurements() {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let crate_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let script = crate_root.join("../../experiments/bench/task_082_btree_sqlite.py");
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    // Separate target directory prevents Cargo's parent test-run build lock
    // from deadlocking a nested release build.
    let target = std::env::temp_dir().join(format!(
        "opdb-task084-release-{}-{nonce}", std::process::id()
    ));
    let build = Command::new("cargo")
        .current_dir(&crate_root)
        .arg("build").arg("--offline").arg("--release")
        .arg("--bin").arg("task_082_btree")
        .arg("--target-dir").arg(&target)
        .output().expect("cargo is required for the release benchmark");
    assert!(build.status.success(), "release build failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr));
    let binary = target.join("release/task_082_btree");
    assert!(binary.is_file(), "release binary missing: {}", binary.display());
    let output = Command::new("python3")
        .arg(script)
        .arg("--binary").arg(&binary)
        .arg("--rounds").arg("15")
        .arg("--rows").arg("48")
        .arg("--batch").arg("12")
        .arg("--seed").arg("82021")
        .arg("--value-sizes").arg("16").arg("256")
        .output().expect("python3 with sqlite3 required for TASK-084");
    assert!(output.status.success(),
        "TASK-084 release benchmark failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("TASK_082_JSON="), "missing raw release samples");
    println!("TASK_084_RELEASE_PROFILE=release");
    println!("{stdout}");
    fs::remove_dir_all(&target).expect("cleanup of release benchmark build");
}
