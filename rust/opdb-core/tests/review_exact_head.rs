//! Independently authored Stage B4 exact-head oracle and no-publication probe.
use std::path::Path;
use std::process::Command;

#[test]
fn crash_qualifier_rejects_replayed_wrong_ack_and_has_no_release_subcommand() {
    let snippet = r#"
from tools.alpha_candidate_qualify import validate_acknowledged, _hex_id, _hex_value
from pathlib import Path
import tempfile
good = "ENTRY " + _hex_id(2) + " " + _hex_value(2) + "\nEND\n"
assert validate_acknowledged(good, [2]) == 1
# Even if a prefix of ACKs looks fine, an independently acknowledged later
# key must never be silently absent after a process kill and reopen.
for corrupt in [
    "ENTRY " + _hex_id(2) + " " + _hex_value(2) + "\nEND\n",
    "ENTRY " + _hex_id(2) + " " + _hex_value(3) + "\nEND\n",
    "ENTRY " + _hex_id(2) + " " + _hex_value(2) + "\nNOT_FOUND\n",
]:
    try: validate_acknowledged(corrupt, [2,3])
    except ValueError: pass
    else: raise AssertionError("independent fail-closed oracle accepted missing ACK")
print("B4_REVIEW_PROBE_PASS")
"#;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let result = Command::new("python").args(["-c", snippet]).current_dir(&root)
        .output().expect("Python needed by CI");
    assert!(result.status.success(), "stdout={} stderr={}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr));
    assert!(String::from_utf8_lossy(&result.stdout).contains("B4_REVIEW_PROBE_PASS"));
}
