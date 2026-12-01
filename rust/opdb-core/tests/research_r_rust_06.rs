//! R-RUST-06: bounded repeated aggregate computation on the Rust B-tree.
#[path = "../../../research/rust/r01_aggregate.rs"]
mod r01_aggregate;
#[path = "../../../research/rust/btree_latency.rs"]
mod btree_latency;
use std::env;

const SEED: u64 = 719;
const OPS: usize = 120;
const GROUPS: usize = 8;
const SHA: &str = "0000000000000000000000000000000000000000";
const INJECT_MODEL_FAULT: bool = false;

#[test]
fn research_r_rust_06() {
    match r01_aggregate::run(SEED, OPS, GROUPS, INJECT_MODEL_FAULT) {
        Ok(report) => {
            let scan_rate = report.scanned.count as f64 * 1_000_000_000.0 / report.scanned.total_ns.max(1) as f64;
            let index_rate = report.indexed.count as f64 * 1_000_000_000.0 / report.indexed.total_ns.max(1) as f64;
            println!("{{\"hypothesis\":\"R-RUST-06\",\"engine\":\"rust\",\"result\":\"PASS\",\"commit\":\"{}\",\"seed\":{},\"config\":{{\"ops\":{},\"groups\":{},\"initial_rows\":{},\"inject_model_fault\":{}}},\"build_ns\":{},\"maintenance\":{{\"count\":{},\"p50_ns\":{},\"p95_ns\":{},\"p99_ns\":{},\"total_ns\":{}}},\"scan\":{{\"count\":{},\"p50_ns\":{},\"p95_ns\":{},\"p99_ns\":{},\"total_ns\":{},\"queries_per_sec\":{:.2}}},\"indexed_sum\":{{\"count\":{},\"p50_ns\":{},\"p95_ns\":{},\"p99_ns\":{},\"total_ns\":{},\"queries_per_sec\":{:.2}}},\"evidence\":{{\"steps\":{},\"inserted\":{},\"replaced\":{},\"deleted\":{},\"missing_deletes\":{},\"aggregate_checks\":{},\"oracle_row_checks\":{}}},\"os\":\"{}\",\"arch\":\"{}\",\"rustc\":\"{}\",\"limits\":\"one bounded in-memory run; aggregate is research harness code, not native Lens; timings observational, no SQLite or production comparison\"}}",
                SHA, report.seed, report.steps, report.groups, report.initial_rows, INJECT_MODEL_FAULT,
                report.build_ns, report.maintenance.count, report.maintenance.p50_ns, report.maintenance.p95_ns, report.maintenance.p99_ns, report.maintenance.total_ns,
                report.scanned.count, report.scanned.p50_ns, report.scanned.p95_ns, report.scanned.p99_ns, report.scanned.total_ns, scan_rate,
                report.indexed.count, report.indexed.p50_ns, report.indexed.p95_ns, report.indexed.p99_ns, report.indexed.total_ns, index_rate,
                report.stats.steps, report.stats.inserted, report.stats.replaced, report.stats.deleted, report.stats.missing_deletes, report.stats.aggregate_checks, report.stats.oracle_row_checks,
                env::consts::OS, env::consts::ARCH, option_env!("RUSTC_VERSION").unwrap_or("not-recorded"));
        }
        Err(failure) => {
            println!("{{\"hypothesis\":\"R-RUST-06\",\"engine\":\"rust\",\"result\":\"FAIL\",\"commit\":\"{}\",\"seed\":{},\"config\":{{\"ops\":{},\"groups\":{},\"inject_model_fault\":{}}},\"error\":\"{}\",\"evidence\":{{\"steps\":{},\"aggregate_checks\":{},\"oracle_row_checks\":{}}},\"command\":\"cargo test --offline --test research_r_rust_06 -- --nocapture\",\"limits\":\"bounded in-memory model probe; not a native Lens or production benchmark\"}}",
                SHA, SEED, OPS, GROUPS, INJECT_MODEL_FAULT, failure.message,
                failure.stats.steps, failure.stats.aggregate_checks, failure.stats.oracle_row_checks);
            panic!("{}", failure.message);
        }
    }
}
