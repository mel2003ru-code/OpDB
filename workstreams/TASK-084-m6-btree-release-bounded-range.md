# TASK-084 — Rust B-tree bounded range and optimized Release comparison

**Owner priority (2026-12-03):** investigate OpDB's measured loss to SQLite
without weakening correctness, durability tests or the historical result.

## Goal
Replace the current full-tree read/filter for a bounded on-disk B-tree range
with ordered subtree pruning. Independently rerun TASK-082 SQLite WAL/FULL
comparison against an **optimized Rust --release binary**, retaining the
existing debug measurements and test unchanged.

## Implementation
- Read only the pages whose separator-key intervals can intersect the requested
  inclusive lower/upper bounds. Preserve lexicographic order and error poisoning.
- No changes to the on-disk format, publication, fsync, WAL, MVCC, Python Lens,
  or other storage engines. No unsafe page cache that could hide corruption.
- Compile a separate Rust release benchmark binary from within the normal
  Rust test job, into its own temporary target dir to avoid Cargo lock deadlock.
- Reuse the original independent Python oracle and byte-identical TASK-082
  parameters for the release run: 15 paired fresh databases, 48 rows, batches
  of 12, 16/256 byte values, seed 82021 and all three workloads.

## Verification
- New Rust test compares results with an independently constructed BTreeMap
  across nested/multiple page levels, open and closed endpoints, exact keys,
  absent keys, reversed ranges, and reopen.
- A changed page on the visited path must be rejected, poisoning the handle.
- Normal `cargo test --offline`, Python regression tests, protected-files gate,
  and a separately authored odd-input check on exact PR HEAD are required.
- Original debug benchmark is retained; new release benchmark must expose raw
  15-pair samples and p95/p99, machine identity, commit, SQLite versions.
- No speed claims until actual CI logs and independent outputs confirm them.
  If optimized OpDB still loses, record that clearly.

## Future work (separate tasks)
- True path-copy COW mutations instead of rebuilding all pages.
- A validated, bounded page cache that preserves external-corruption semantics.
- Larger datasets (100 / 10k / 100k keys) with explicit runtime and disk budget.
  This task alone makes no claim about those scenarios.

## Exact manual Release reproduction (Linux)
Run on a quiet machine with Python 3, SQLite and Rust installed:

```sh
cd rust/opdb-core
cargo build --offline --release --bin task_082_btree
cd ../..
python3 experiments/bench/task_082_btree_sqlite.py \
  --binary rust/opdb-core/target/release/task_082_btree \
  --rounds 15 --rows 48 --batch 12 --seed 82021 \
  --value-sizes 16 256
```

The standard `cargo test --offline` also triggers the separate Release
comparison in `task_082_btree_sqlite_bench.rs`; it does not replace the
original debug comparison. Preserve raw output and report regressions.
