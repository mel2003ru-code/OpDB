# Benchmark: equal process boundary

- Date: 2026-12-22
- Status: **SCRIPT READY — no numbers published yet.** The raw JSON this
  produces is a data file, not a published result.

## Why this harness exists

`experiments/bench/lsm_compare.py` compares SQLite (called from Python,
`sqlite3` module) with the Rust LSM (native child process). The two contenders
then have different call boundaries, so the timing is a language-comparison,
not an engine comparison. This harness launches both contenders as separate
child processes from the same parent process, so the language boundary is
identical:

- SQLite child: a child Python process running `SqliteContender`
  (`experiments/bench/sqlite_contender.py`) over the same generated rows
  (`experiments/bench/data.py`), reporting internal `insert_ms`, `close_ms`
  and a fresh-reopen verification.
- OpDB LSM child: the release binary of `rust/opdb-core/examples/lsm_bulk.rs`,
  exactly as in `lsm_compare`, reporting `insert_ms`, `close_ms` and its
  internal model verification.

Each child reports its own internal timing; the parent additionally times the
full child wall time. A sample carries:

- `insert_ms` — inside the child, around the insert/flush path
  (engine-only time, comparable across engines);
- `wall_ms` — parent-measured time of the whole child process;
- `parent_wall_minus_internal_ms` — launch + interpreter/child startup cost,
  the asymmetric part reported separately instead of hidden in the insert time.

## Protocol

- Same rows for both contenders (`make_rows(n, seed, value_bytes)`).
- SQLite: WAL, `synchronous=FULL`, one transaction per batch.
- Rust LSM: `SyncPolicy::EveryBatch`, 4 MiB estimated memtable flush,
  compaction at 4 tables, batches of 1,000 rows (same as `lsm_compare`).
- Fresh database file per run, alternating contender order, fresh temp dirs.
- 15 paired runs per cell by default; the report states `protocol_run_count_met`.
- `--runs` can be lowered for a smoke test, but the report keeps the actual
  run count; do not publish a smoke run as an official result.

## How to run

From the repository root, with `cargo` available on PATH:

```
python -m experiments.bench.process_boundary \
    --sizes 10000,100000 --value-bytes 16,256 --runs 15 \
    --output docs/benchmarks/PROCESS_BOUNDARY_<date>.json
```

The parent process builds the release binary (`cargo build --release --offline
--example lsm_bulk`), as `lsm_compare` does. The raw JSON carries commit SHA,
command, machine, rustc, seed and per-cell samples; it is safe to commit as
raw evidence like other files in `docs/benchmarks/`.

## Scope and limits

- Bulk insert only. The report does not measure point or range reads,
  single-row inserts, updates, deletes, transactions, crash recovery, peak
  RAM or on-disk size.
- Same parent process, different engines: this is a cleanest-possible
  process-boundary comparison, but it is still not a same-language
  comparison. For a true Rust-vs-Rust measurement use a Rust binding to
  SQLite (e.g. rusqlite) — that needs an owner decision on external crates
  before it can be added.
- Bulk insert at ≤ 100,000 rows and ≤ 256-byte values (bounded workload).
- Numbers from this harness are indicative; only publish after a clean
  run on the intended host with `git status` clean, exactly like the other
  benchmark protocols in this directory.
