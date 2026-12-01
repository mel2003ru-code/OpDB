//! Independently authored exact-head negative control: both PR and main SHA binding.
use std::fs;
use std::path::Path;

#[test]
fn push_and_pr_main_sha_are_identical_at_both_builder_and_verifier() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.github/workflows/alpha-candidate-dry-run.yml");
    let source = fs::read_to_string(path).expect("workflow must be present");
    let bindings: Vec<_> = source.lines()
        .filter(|s| s.trim_start().starts_with("CANDIDATE_SHA: "))
        .collect();
    assert_eq!(bindings.len(), 2, "both jobs must pin the source SHA");
    for binding in bindings {
        assert!(binding.contains("github.event.inputs.candidate_sha"), "{binding}");
        assert!(binding.contains("github.event.pull_request.head.sha"), "{binding}");
        assert!(binding.contains("|| github.sha"), "push event lost SHA: {binding}");
    }
    assert!(source.contains("test \"$(git rev-parse HEAD)\" = \"$CANDIDATE_SHA\""));
}
