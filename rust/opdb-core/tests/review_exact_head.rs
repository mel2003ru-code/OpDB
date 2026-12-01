//! Independent exact-head release preflight probe, not part of PR #227.
use std::path::Path;
use std::process::Command;

#[test]
fn missing_external_evidence_never_allows_alpha_publication() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new("python")
        .current_dir(root)
        .args([
            "-m", "tools.release_gate",
            "--candidate-sha", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "--evidence", "/definitely-not-present/opdb-alpha-evidence.json",
        ])
        .output()
        .expect("Python 3 must be available in the exact-head CI workflow");
    assert_eq!(output.status.code(), Some(2), "{:?}", output);
    let response = String::from_utf8_lossy(&output.stdout);
    assert!(response.contains("\"decision\": \"HOLD\""), "{}", response);
    assert!(response.contains("\"publish_authorized\": false"), "{}", response);
    assert!(response.contains("EVIDENCE_SCHEMA_MISSING"), "{}", response);
    assert!(!response.contains("\"preflight\": \"PASS\""), "{}", response);
}
