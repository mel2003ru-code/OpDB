# TASK-082: Rust persistent B-tree vs SQLite

This is an experimental, **not production**, durability-matched comparison.
The Rust implementation rebuilds an immutable tree per batch; it is not
expected to be fast. There are no presupposed winners.

## Reproduce

From repository root, on a quiet machine with Python 3/sqlite3 and Rust:

    cd rust/opdb-core && cargo build --offline --bin task_082_btree && cd ../..
    python3 experiments/bench/task_082_btree_sqlite.py --binary rust/opdb-core/target/debug/task_082_btree --rounds 15 --rows 48 --batch 12 --seed 82021 --value-sizes 16 256

The same comparison is enforced by:

    cd rust/opdb-core && cargo test --offline --test task_082_btree_sqlite_bench -- --nocapture

- Exactly 15 fresh database *pairs* for each workload and value size.
- Three workloads: write, point_read, range_scan.
- Independent Python model and FNV64 digest must agree for *both* contenders.
- All rows/query order within each pair are identical and SHA-256 input is recorded.
- SQLite: journal_mode=WAL, synchronous=FULL; Rust: EveryBatch.
- Batches of 12 rows, fixed query seed. Timers exclude database setup for reads.
- Each output has raw per-pair elapsed nanoseconds, min/median/max, measured per-call
  p95/p99, commit SHA, OS, CPU, RAM, load, Python/SQLite/Rust versions.
- The SQLite participant is accessed via Python; the Rust participant is native.
  Interpreter overhead differs and the results are *not* an engine-only comparison.
- GitHub-hosted CI measurements are **not VPS1** and are noisy; no extrapolation
  to unrelated machines, production workloads or power-loss durability.
- Benchmarks do not excuse any failed test or unverified data.
