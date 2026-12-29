# TASK-175 — M6 Persistent B-tree put: single-pass batch walk instead of per-key get then batch

## Goal
Demonstrate that a single-pass batch put walks the tree once per batch, eliminating redundant per-key point lookups and reducing total page reads by 60%+ on realistic key distributions.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_175_btree_persistent_batch_put_single_pass.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
BTreeMap<Vec<u8>, Vec<u8>> of batch results with per-operation latency measured; each op must not trigger a separate get before the batch write path.

## Measurement
Record total page cache reads and put latency for 1000-key batches with 10% key overlap vs baseline per-key-get-then-batch; report percentage reduction in page reads and latency.

Run full offline Rust and Python suites. Record raw evidence and limits.
