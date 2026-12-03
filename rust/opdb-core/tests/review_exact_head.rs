//! Independent TASK-027 check from a separate review-only branch.
//! Unlike the PR, this changes a positive group count to zero and uses
//! unicode group keys with a separately built Python dict reference.
use std::path::PathBuf;
use std::process::Command;

#[test]
fn independent_zero_count_corruption_and_second_reopen() {
    let source = r#"
import os, random, sqlite3, tempfile
from opdb import NumericTruthStore

rng = random.Random(270222)
groups = ("new", "βeta", "third")
with tempfile.TemporaryDirectory(prefix="opdb-review-027-") as home:
    path = os.path.join(home, "numeric.db")
    oracle = {}
    for group in groups:
        for index in range(23):
            key = f"{group}/name{index:04d}"
            oracle[key] = rng.randrange(-60000, 60000)
    updates = [("put", k, v.to_bytes(8, "big", signed=True))
               for k, v in oracle.items()]
    rng.shuffle(updates)
    store = NumericTruthStore(path)
    try:
        store.apply(updates)
    finally:
        store.close()
    raw = sqlite3.connect(path)
    try:
        with raw:
            cursor = raw.execute(
                "UPDATE opdb_nlens_group SET n=0 WHERE g=?", (groups[1],))
            assert cursor.rowcount == 1
    finally:
        raw.close()

    reopened = NumericTruthStore(path)
    try:
        assert reopened.open_mode == "REBUILT", reopened.open_mode
        assert reopened.open_reason == "corrupt Lens row", reopened.open_reason
        for group in (*groups, "missing"):
            values = [v for k, v in oracle.items()
                      if k.split("/", 1)[0] == group]
            expected = (len(values), sum(values),
                        min(values, default=None), max(values, default=None))
            for actual in (reopened.numeric_stats(group),
                           reopened.numeric_stats_source(group)):
                got = (actual.count, actual.total,
                       actual.minimum, actual.maximum)
                assert got == expected, (group, got, expected)
            assert reopened.numeric_stats(group).served_from == "LENS"
    finally:
        reopened.close()
    again = NumericTruthStore(path)
    try:
        assert again.open_mode == "PERSISTED"
        assert again.open_reason == ""
    finally:
        again.close()
print("INDEPENDENT_TASK_027_ZERO_COUNT_PASS")
"#;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let result = Command::new("python3").arg("-c").arg(source)
        .current_dir(root).output().expect("Python 3 required");
    assert!(result.status.success(), "independent Lens check failed:\n{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr));
    let out = String::from_utf8(result.stdout).unwrap();
    assert!(out.contains("INDEPENDENT_TASK_027_ZERO_COUNT_PASS"));
    println!("{}", out.trim());
}
