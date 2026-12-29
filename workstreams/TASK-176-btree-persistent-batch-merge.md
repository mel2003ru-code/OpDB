# TASK-176 — M6 Persistent B-tree batch merge: single-pass walk instead of per-key get then batch

## Goal
Demonstrate that a single-pass batch merge over existing entries avoids redundant point lookups and reduces allocation overhead by at least 30% versus per-key get then batch.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_176_btree_persistent_batch_merge.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
BTreeMap<Vec<u8>, Vec<u8>> of merged entries produced from a batch of put and delete mutations; each key appears at most once; no per-key get call in the merge path; integration test confirms merge output matches sequential apply of individual ops.

## Measurement
Wall-clock time and allocation count for merging 10000 mutations via single-pass walk versus per-key get then batch; both paths produce identical final state; single-pass path shows statistically fewer allocations and lower latency.

Run full offline Rust and Python suites. Record raw evidence and limits.
