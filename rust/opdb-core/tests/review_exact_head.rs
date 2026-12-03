//! Independently reproduce both primary cells and a different-seed workload.
use std::path::PathBuf;
use std::process::Command;

fn run(seed: &str, rows: &str, sizes: &[&str], label: &str) {
    let script=PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../experiments/bench/task_082_btree_sqlite.py");
    let result=Command::new("python3").arg(script)
        .arg("--binary").arg(env!("CARGO_BIN_EXE_task_082_btree"))
        .args(["--replacement","--rounds","15","--rows",rows,"--seed",seed,"--value-sizes"])
        .args(sizes).output().unwrap();
    assert!(result.status.success(),"{}\n{}",
        String::from_utf8_lossy(&result.stdout),String::from_utf8_lossy(&result.stderr));
    let out=String::from_utf8(result.stdout).unwrap();
    assert!(out.starts_with("TASK_087_JSON="));
    assert_eq!(out.matches("\"pages_appended\"").count(),15*sizes.len());
    assert_eq!(out.matches("\"raw_call_ns\"").count(),30*sizes.len());
    // Parse the data using a separate standard-library validator. Verify
    // summary statistics, all per-call samples and final oracle agreement.
    let validator=r#"
import sys,json,statistics
r=json.loads(sys.argv[1])
assert r['rounds']==15 and r['updates']==20
for cell in r['results']:
    for engine in ('sqlite','rust'):
        runs=cell['raw_pairs'][engine]
        assert len(runs)==15
        sums=[]
        for run in runs:
            calls=run['raw_call_ns']
            assert len(calls)==20 and all(x>0 for x in calls)
            assert run['count']==cell['oracle']['count']
            assert run['digest']==cell['oracle']['digest']
            assert run['p95_ns']==sorted(calls)[18]
            assert run['p99_ns']==max(calls)
            assert sum(calls)==run['elapsed_ns']
            if engine=='rust':
                assert len(run['pages_appended'])==20
                assert all(x>0 for x in run['pages_appended'])
            sums.append(sum(calls))
        s=cell['summary_ns'][engine]
        assert (s['min'],s['median'],s['max'])==(min(sums),statistics.median(sums),max(sums))
"#;
    let payload=out.trim().strip_prefix("TASK_087_JSON=").unwrap();
    let valid=Command::new("python3").args(["-c",validator,payload]).status().unwrap();
    assert!(valid.success());
    println!("{label}={payload}");
}
#[test]
fn independent_primary_reproduction_and_second_seed() {
    run("87021","180",&["16","256"],"TASK_087_OFFICIAL_JSON");
    run("87099","72",&["32"],"TASK_087_REVIEW_JSON");
}
