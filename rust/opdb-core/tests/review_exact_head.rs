#[path = "../../../research/rust/btree_latency.rs"]
mod btree_latency;

#[test]
fn independently_seeded_uneven_btree_latency_workload() {
    let report = btree_latency::run(0x71A52026, 701, 503, 7);
    assert_eq!(report.point.count, 503);
    assert_eq!(report.range.count, 503);
    assert_eq!(report.verified_checks, 1006);
    assert!(report.build_ns > 0);
    for metric in [&report.point, &report.range] {
        assert!(metric.min_ns <= metric.p50_ns);
        assert!(metric.p50_ns <= metric.p95_ns);
        assert!(metric.p95_ns <= metric.p99_ns);
        assert!(metric.p99_ns <= metric.max_ns);
        assert!(metric.total_ns >= metric.max_ns);
    }
    println!("REVIEW_METRICS seed={} keys={} ops={} degree={} build_ns={} point={:?} range={:?} checks={}",
        report.seed, report.keys, report.ops, report.degree, report.build_ns, report.point, report.range, report.verified_checks);
}
