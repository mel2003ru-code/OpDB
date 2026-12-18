# TASK-113 — M6 B-tree cache with a larger working set

## Goal
Test a working set substantially larger than the configured cache. Alternate a hot key set with a full scan and mutations under FIFO, LRU and disabled cache. Verify results against BTreeMap, bounded allocation and real evictions when exposed by stats. Reopen and verify data. No timing claims or engine changes.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_113_btree_cache_working_set.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap oracle where applicable. Run full offline Rust and Python suites. Record actual results and report limitations honestly.
