# TASK-126 — M6 pinned B-tree snapshot index budget after COW

## Goal
Test RootPublisher snapshots with exact and insufficient frozen index budgets after multiple copy-on-write generations leave unreachable physical pages. Calculate the budget from physical page count and the public index contract. Verify old pinned roots remain readable after rejected snapshots and writer drop, future page IDs are rejected, and successful snapshots preserve independent BTreeMap data. No engine changes.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_126_btree_snapshot_index_budget.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap oracle where applicable. Run full offline Rust and Python suites. Record actual results and report limitations honestly.
