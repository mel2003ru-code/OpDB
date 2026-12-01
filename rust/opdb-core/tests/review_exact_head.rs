//! Independent Stage C1 no-auth read-only gate negative reviewer probe.
use std::path::Path;
use std::process::Command;

#[test]
fn gh_gate_cannot_trust_forged_success_from_other_repo_or_pr() {
    let snippet = r#"
from tests.test_alpha_release_decision import valid
from tools.alpha_release_decision import judge
a = valid()
assert judge(*a) == []
for mutation in ("wrong_owner", "wrong_workflow", "missing_step", "approval_boolean"):
    case = valid()
    if mutation == "wrong_owner":
        case[2]["head_repository"]["full_name"] = "stranger/OpDB"
    elif mutation == "wrong_workflow":
        case[2]["path"] = ".github/workflows/evil.yml"
    elif mutation == "missing_step":
        case[3][0]["steps"] = []
    else:
        case[4]["approval_pr"] = True
    assert judge(*case), mutation
print("INDEPENDENT_C1_GH_GATE_NEGATIVE_PASS")
"#;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let result = Command::new("python").args(["-c", snippet]).current_dir(root)
        .output().expect("python 3 in CI");
    assert!(result.status.success(), "stdout={} stderr={}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr));
    assert!(String::from_utf8_lossy(&result.stdout)
        .contains("INDEPENDENT_C1_GH_GATE_NEGATIVE_PASS"));
}
