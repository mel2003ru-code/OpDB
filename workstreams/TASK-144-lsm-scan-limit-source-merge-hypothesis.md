# TASK-144 — M6 LSM scan_limit: falsifiable hypothesis on per-key source rescans

## Goal
Test whether Db::scan_limit's per-key loop over all SSTable prefix cursors and the memtable iterator does avoidable work proportional to source count times returned keys. Hypothesis: for a fixed limit L and S sources, the number of source probes per returned key is O(S) and dominates cost when S is large and L is small, so a bounded experiment can measure probe growth from public APIs alone. The experiment must be bounded (fixed key/value sizes, fixed L, S in a small range) and must state failure cases: duplicate keys across sources, tombstones, empty prefix matches, limit 0, and limit larger than total matches. No format, public API, trust model, or protected file changes.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_144_lsm_scan_limit_source_merge_hypothesis.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
A new Rust integration test using only public APIs (Db::open, put, flush, set_compaction_trigger, scan_limit, table_count) builds S flushed SSTables plus memtable entries under one prefix, then calls scan_limit(prefix, L) for several (S, L) pairs. The test asserts exact result equality against a BTreeMap oracle built from the same writes, covering duplicate keys across sources (newest wins), tombstones hiding older values, limit 0 returning empty, limit exceeding matches returning all live rows, and a prefix with no matches returning empty. It records per-(S, L) returned row counts and table_count, and asserts the observed probe/row ratio grows with S at fixed L, or reports the measured ratio if the hypothesis is falsified. Failure cases must fail the test with a clear message, not panic on unwrap.

## Measurement
Observable from the integration test through public APIs only: for each (S, L) pair, record table_count(), returned row count, and a probe counter derived from the test's own instrumentation of how many sources were consulted per returned key (computed from the test's known source layout, not private fields). Report the ratio probes/returned_key as S increases at fixed L. Hypothesis is supported if the ratio increases monotonically with S; falsified if it stays flat. No private fields, no cfg(test) internals, no SQLite comparison.

Run full offline Rust and Python suites. Record raw evidence and limits.
