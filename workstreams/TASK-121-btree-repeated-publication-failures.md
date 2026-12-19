# TASK-121 — M6 repeated B-tree publication recovery

## Goal
Exercise successive publication failures and reopens on the same persistent B-tree. Use public batch_with_hook and commit boundaries. After each failure reopen and compare the visible generation with an independent BTreeMap according to the manifest rename boundary. Include previously acknowledged writes, replacement and deletion, fail-closed writer behavior and subsequent successful writes. Use bounded cycles and temporary files. No power-loss claims or engine changes.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_121_btree_repeated_publication_failures.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap oracle where applicable. Run full offline Rust and Python suites. Record actual results and report limitations honestly.
