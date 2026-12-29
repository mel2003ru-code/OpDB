# TASK-176 — M6 Persistent B-tree put: single-pass batch walk with index scan instead of per-key get

## Goal
Demonstrate that a single-pass batch put walk can validate all keys against the B-tree index in one traversal, reducing redundant point lookups and measurable put latency versus per-key get then batch.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_176_btree_persistent_batch_put_single_pass_index_scan.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
BTreeMap { single_pass_puts: u64, per_key_lookups: u64, latency_ratio: f64 }

## Measurement
Record put latency and per-key lookup count for single-pass batch walk versus per-key get-then-batch on 10k-key insert workload; report latency_ratio as single_pass_time / per_key_time.

Run full offline Rust and Python suites. Record raw evidence and limits.
