#[path = "../../../research/rust/r05_prediction.rs"]
mod r05_prediction;

#[test]
fn independent_phase_change_runs_match_all_counters() {
    for (seed, ops, groups) in [(0, 1200, 8), (0xdead_beef, 4096, 64), (91, 1000, 17)] {
        let report = r05_prediction::run(seed, ops, groups, false).expect("bounded probe should pass");
        assert_eq!(report.seed, seed);
        assert_eq!(report.attempted + 8, ops);
        assert!(report.admitted > 0);
        assert!(report.rejected > 0);
        assert!(report.wrong_predictions <= report.admitted);
        assert_eq!(report.decision_checks, ops);
    }
}

#[test]
fn injected_oracle_counter_fault_is_rejected() {
    let failure = r05_prediction::run(0xdead_beef, 4096, 64, true)
        .expect_err("deliberate independent-counter fault must fail");
    assert!(failure.message.contains("counters differ from independent reference"));
}
