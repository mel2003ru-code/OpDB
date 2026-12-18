# TASK-108 — M6 avoid repeated B-tree open traversal

## Goal
Remove the second full row traversal on open after RootPublisher has already verified reachable pages. Count rows during the validated traversal. The internal recovery traversal may additionally return the row count while preserving the existing verify_reachable interface and page-count semantics and all corruption checks. Test empty, multi-level, reopened COW trees with old unreachable pages and corrupt reachable pages. Compare entries and row counts with BTreeMap. Measure page reads when observable.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs, rust/opdb-core/src/btree_manifest.rs, rust/opdb-core/src/btree_recovery.rs. Add only rust/opdb-core/tests/task_108_btree_open_traversal.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap oracle where applicable. Run full offline Rust and Python suites. Record actual results and report limitations honestly.
