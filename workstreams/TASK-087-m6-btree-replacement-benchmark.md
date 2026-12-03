# TASK-087 — M6 paired SQLite vs persistent B-tree replacement benchmark

## Goal

Measure whether TASK-086's path-only COW replacement actually changes
durable point-update latency, not merely the number of appended pages.
Produce reproducible, **honest** new per-pair numbers on the same host
for SQLite and experimental OpDB. Publish negative results equally.
This task measures engine behavior; it is not a process-only task.

## Implementation

- Extend the existing reproducible TASK-082 benchmarking runner under
  `experiments/bench/` and the existing Rust benchmark binary. Add a
  **replacement of an existing key** workload without deleting or weakening
  any earlier point read, range scan or insert workloads.
- Build the initial sorted database once per fresh pair before the timed
  section (same 180 deterministic keys and 16-/256-byte values). Time
  exactly 20 committed one-key replacements in both contenders, preserving
  the same key/update order, payload and random seed; intentionally update
  some keys more than once.
- SQLite: WAL + synchronous=FULL, one UPDATE within one BEGIN/COMMIT
  transaction per replacement. OpDB: one `Mutation::Put` / EveryBatch
  manifest publication per replacement. Do not mix setup with timed work.
- Reopen each database. Independently calculate the entire final expected
  ordered key/value sequence from the input mutations in plain Python
  (not from either engine); verify counts, records, hashes and key order
  for both contenders on every paired run.
- Run at least **15 fresh paired runs per cell**, alternate contender
  order, record all per-pair elapsed times in nanoseconds, min/median/max
  and truly observed per-call p95/p99. Include exact command, code SHA,
  OS, CPU, RAM, load, Python/SQLite/Rust versions, input SHA-256, seed,
  row count, payload size and durability mode.
- Measure and record OpDB's pages appended for one update alongside the
  timing; retain the independently verified pre-change 25-page baseline
  from TASK-086 as *context only*, not a time comparison.
- Use GitHub-hosted bounded CI or a specifically approved test machine,
  not unthrottled production VPS1. Python SQLite binding overhead and
  native Rust invocation differ: do not call this an engine-only contest.
- No changes to protected files, DB format, durability, SQL interface,
  third-party dependencies, production release gates or existing tests.

## Acceptance

- CI must verify exactly 15 fresh pairs in all required value-size cells,
  including raw evidence, independent reference digests, reopen verification,
  true SQLite WAL/FULL and Rust EveryBatch settings.
- Both positive and negative outcomes must be recorded with actual
  machine information. Do not claim a universal SQLite speedup or
  industrial power-loss safety.
- At least one independently authored second-seed / second-payload
  verification on a review-only branch (real `REVIEW_PROBE_PASS`).
- Full exact-head Python and cargo --offline CI plus protected-files PASS
  are mandatory before any merge.
