#[path = "../../../research/rust/btree_model.rs"]
mod btree_model;

#[test]
fn btree_research_matches_oracle_for_generated_operations() {
    let stats = btree_model::run(0x5EED, 500, 31, false).unwrap();
    assert_eq!(stats.steps, 500);
    assert!(stats.puts > 0);
    assert!(stats.point_checks > 0);
    assert!(stats.range_checks > 0);
}

#[test]
fn btree_research_rejects_deliberately_wrong_reference_state() {
    let error = btree_model::run(0xBADC0DE, 100, 17, true).unwrap_err();
    assert!(error.message.contains("R-RUST-04 model mismatch"), "wrong failure: {error:?}");
}

#[test]
fn hypothesis_is_registered_with_exact_template_placeholders() {
    let registry = include_str!("../../../research/hypotheses.json");
    let template = include_str!("../../../research/rust/r_rust_04.rs.tmpl");
    assert!(registry.contains("R-RUST-04"));
    assert!(registry.contains("r_rust_04.rs.tmpl"));
    let rendered = template
        .replace("__SEED__", "719")
        .replace("__OPS__", "120")
        .replace("__KEYS__", "31")
        .replace("__SHA__", "0000000000000000000000000000000000000000");
    assert_eq!(rendered, include_str!("research_r_rust_04.rs"));
    for placeholder in ["__SEED__", "__OPS__", "__KEYS__", "__SHA__"] {
        assert_eq!(template.matches(placeholder).count(), 1, "{placeholder}");
    }
}
