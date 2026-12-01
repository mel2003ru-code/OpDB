//! R-RUST-11: synthetic phase-change prediction admission guard.
#[path = "../../../research/rust/r05_prediction.rs"]
mod r05_prediction;

const SEED: u64 = 733;
const OPS: usize = 800;
const KEY_GROUPS: usize = 64;
const SHA: &str = "0000000000000000000000000000000000000000";
const INJECT_MODEL_FAULT: bool = false;

#[test]
fn research_r_rust_11() {
    let report = r05_prediction::run(SEED, OPS, KEY_GROUPS, INJECT_MODEL_FAULT)
        .unwrap_or_else(|failure| panic!("{} at event {} after {} prefix checks", failure.message, failure.step, failure.checks));
    println!("{{\"hypothesis\":\"R-RUST-11\",\"engine\":\"rust_synthetic_prediction_guard\",\"result\":\"PASS\",\"commit\":\"{}\",\"seed\":{},\"config\":{{\"ops\":{},\"key_groups\":{},\"inject_model_fault\":{}}},\"evidence\":{{\"attempted\":{},\"admitted\":{},\"rejected\":{},\"wrong_predictions\":{},\"independent_prefix_checks\":{}}},\"limits\":\"Synthetic phase changes and assumed confidence/cost thresholds only; not a Rust query optimizer, Reflex control, SSD prefetch, or production performance claim\"}}",
        SHA, report.seed, report.ops, report.key_groups, INJECT_MODEL_FAULT,
        report.attempted, report.admitted, report.rejected, report.wrong_predictions, report.decision_checks);
    assert_eq!(report.attempted + 8, OPS);
    assert!(report.admitted > 0);
    assert!(report.rejected > 0);
    assert!(report.wrong_predictions <= report.admitted);
    assert_eq!(report.decision_checks, OPS);
}

#[test]
fn research_r_rust_11_rejects_reference_fault_and_invalid_bounds() {
    let fault = r05_prediction::run(SEED, OPS, KEY_GROUPS, true).expect_err("reference fault must fail");
    assert!(fault.message.contains("counters differ from independent reference"));
    let bounds = r05_prediction::run(SEED, 99, KEY_GROUPS, false).expect_err("small workload must fail");
    assert!(bounds.message.contains("workload bounds rejected"));
    let groups = r05_prediction::run(SEED, OPS, 7, false).expect_err("small domain must fail");
    assert!(groups.message.contains("workload bounds rejected"));
}
