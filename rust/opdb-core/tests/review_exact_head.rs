//! Independent Stage B1 exact-head probe: absent attestation is never a release.
use std::path::Path;
use std::process::Command;

#[test]
fn alpha_candidate_has_no_publish_mode_and_untrusted_verify_fails_closed() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let illegal = Command::new("python")
        .current_dir(&root)
        .args(["-m", "tools.alpha_candidate", "publish"])
        .output()
        .expect("Python 3 must be available in review CI");
    assert!(!illegal.status.success(), "dry-run tool must have no publish subcommand");

    let verify = Command::new("python")
        .current_dir(&root)
        .args(["-m", "tools.alpha_candidate", "verify", "--manifest",
               "/nonexistent/opdb-alpha-candidate/manifest.json", "--sha",
               "ffffffffffffffffffffffffffffffffffffffff"])
        .output()
        .expect("Python 3 must be available in review CI");
    assert_eq!(verify.status.code(), Some(2), "{verify:?}");
    let out = String::from_utf8_lossy(&verify.stdout);
    assert!(out.contains("\"decision\": \"HOLD\""), "{out}");
    assert!(out.contains("\"publish_authorized\": false"), "{out}");
}
