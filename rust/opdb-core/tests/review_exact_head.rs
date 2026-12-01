//! Independently authored exact-head negative control for Stage B3 archive.
use std::path::Path;
use std::process::Command;

#[test]
fn forged_duplicate_manifest_components_cannot_pass_verification() {
    let source = r#"
from tools.alpha_candidate import write_archive, verify, digest
from pathlib import Path
import tempfile, json
sha = "f" * 40
with tempfile.TemporaryDirectory() as temp:
    root = Path(temp)
    tar = root / ("opdb-dryrun-" + sha[:12] + ".tar.gz")
    members = [(name, b"independent-oracle", name.startswith("bin/")) for name in (
        "source/LICENSE", "source/README.md", "source/rust/opdb-core/Cargo.toml",
        "source/rust/opdb-core/src/lib.rs", "source/rust/opdb-core/src/alpha_cli.rs",
        "source/rust/opdb-core/examples/alpha_cli.rs", "bin/alpha_cli", "bin/lsm_bulk")]
    write_archive(tar, members)
    manifest = root / "manifest.json"
    good = dict(schema=1, candidate_sha=sha, platform="linux-x86_64",
                artifact=tar.name, sha256=digest(tar), size=tar.stat().st_size,
                member_count=len(members), kind="DRY_RUN_ONLY",
                publish_authorized=False, components=["alpha_cli", "lsm_bulk"])
    manifest.write_text(json.dumps(good))
    assert verify(manifest, sha)["decision"] == "HOLD"
    good["components"] = ["alpha_cli", "lsm_bulk", "alpha_cli"]
    manifest.write_text(json.dumps(good))
    try:
        verify(manifest, sha)
    except ValueError:
        pass
    else:
        raise AssertionError("duplicated component declaration accepted")
print("INDEPENDENT_B3_NEGATIVE_CONTROL_PASS")
"#;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let child = Command::new("python").current_dir(root).args(["-c", source])
        .output().expect("Python must be available in review CI");
    assert!(child.status.success(), "stdout={} stderr={}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr));
    assert!(String::from_utf8_lossy(&child.stdout)
        .contains("INDEPENDENT_B3_NEGATIVE_CONTROL_PASS"));
}
