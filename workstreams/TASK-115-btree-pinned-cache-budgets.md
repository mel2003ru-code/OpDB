# TASK-115 — M6 pinned B-tree roots under distinct cache budgets

## Goal
Test multiple pinned roots with different cache budgets while publishing new pages and reading older roots. Compare each root to its own BTreeMap, verify future pages remain inaccessible and ownership is retained until the last clone drops. Exercise disabled and small caches and reopen. No engine changes.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_115_btree_pinned_cache_budgets.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap oracle where applicable. Run full offline Rust and Python suites. Record actual results and report limitations honestly.
