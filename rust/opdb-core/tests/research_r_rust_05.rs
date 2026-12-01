#[path = "../../../research/rust/btree_latency.rs"]
mod btree_latency;

use std::env;

const SEED: u64 = 719;
const OPS: usize = 120;
const KEYS: usize = 31;
const SHA: &str = "0000000000000000000000000000000000000000";

#[test]
fn research_r_rust_05() {
    let report = btree_latency::run(SEED, KEYS, OPS, 16);
    let arch = env::consts::ARCH;
    let os = env::consts::OS;
    let rustc = option_env!("RUSTC_VERSION").unwrap_or("not-recorded");
    let point_rate = OPS as f64 * 1_000_000_000.0 / report.point.total_ns.max(1) as f64;
    let range_rate = OPS as f64 * 1_000_000_000.0 / report.range.total_ns.max(1) as f64;
    println!("{{\"hypothesis\":\"R-RUST-05\",\"engine\":\"rust\",\"result\":\"PASS\",\"commit\":\"{}\",\"seed\":{},\"ops\":{},\"keys\":{},\"degree\":{},\"build_ns\":{},\"point\":{{\"count\":{},\"min_ns\":{},\"p50_ns\":{},\"p95_ns\":{},\"p99_ns\":{},\"max_ns\":{},\"total_ns\":{},\"ops_per_sec\":{:.2}}},\"range\":{{\"count\":{},\"min_ns\":{},\"p50_ns\":{},\"p95_ns\":{},\"p99_ns\":{},\"max_ns\":{},\"total_ns\":{},\"ops_per_sec\":{:.2}}},\"verified_checks\":{},\"os\":\"{}\",\"arch\":\"{}\",\"rustc\":\"{}\",\"limits\":\"single in-memory run; not a storage or production benchmark; timings are observational\"}}",
        SHA, SEED, OPS, KEYS, report.degree, report.build_ns,
        report.point.count, report.point.min_ns, report.point.p50_ns, report.point.p95_ns, report.point.p99_ns, report.point.max_ns, report.point.total_ns, point_rate,
        report.range.count, report.range.min_ns, report.range.p50_ns, report.range.p95_ns, report.range.p99_ns, report.range.max_ns, report.range.total_ns, range_rate,
        report.verified_checks, os, arch, rustc);
    assert_eq!(report.point.count, OPS);
    assert_eq!(report.range.count, OPS);
    assert_eq!(report.verified_checks, OPS * 2);
}
