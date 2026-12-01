#[path = "../../../research/rust/btree_model.rs"]
mod btree_model;

#[test]
fn alternate_seed_and_configuration_match_reference_and_reject_fault() {
    let stats = btree_model::run(0x71A5_2026, 777, 63, false).unwrap();
    assert_eq!(stats.steps, 777);
    assert!(stats.puts > 100);
    assert!(stats.point_checks > 0);
    assert!(stats.range_checks > 0);
    let failure = btree_model::run(0x71A5_2027, 201, 5, true).unwrap_err();
    assert!(failure.message.contains("R-RUST-04 model mismatch"));
}
