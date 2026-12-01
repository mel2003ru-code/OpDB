#[path = "../../../research/rust/btree_latency.rs"]
mod btree_latency;

#[test]
fn percentiles_use_nearest_rank() {
    let metrics = btree_latency::summarize((1..=100).collect());
    assert_eq!(metrics.min_ns, 1);
    assert_eq!(metrics.p50_ns, 50);
    assert_eq!(metrics.p95_ns, 95);
    assert_eq!(metrics.p99_ns, 99);
    assert_eq!(metrics.max_ns, 100);
}

#[test]
fn deterministic_read_workload_checks_oracle_and_percentile_shape() {
    let report = btree_latency::run(0x8190, 257, 211, 5);
    assert_eq!(report.point.count, 211);
    assert_eq!(report.range.count, 211);
    assert_eq!(report.verified_checks, 422);
    for metric in [&report.point, &report.range] {
        assert!(metric.min_ns <= metric.p50_ns);
        assert!(metric.p50_ns <= metric.p95_ns);
        assert!(metric.p95_ns <= metric.p99_ns);
        assert!(metric.p99_ns <= metric.max_ns);
        assert!(metric.total_ns >= metric.max_ns);
    }
    assert!(report.build_ns > 0);
}
