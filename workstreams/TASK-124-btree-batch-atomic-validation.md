# TASK-124 — M6 B-tree batch validation and duplicate keys

## Goal
Test mixed batches with repeated puts and deletes on the same binary keys. Compare final committed row count and contents with an independent BTreeMap. An empty batch must not publish a generation. A batch containing an oversized record must fail before changing durable bytes or the visible generation, even when valid operations precede it. Reopen and verify subsequent writes. No engine changes.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_124_btree_batch_atomic_validation.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap oracle where applicable. Run full offline Rust and Python suites. Record actual results and report limitations honestly.
