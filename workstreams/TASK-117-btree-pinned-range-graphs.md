# TASK-117 — M6 verify ranges across pinned B-tree roots

## Goal
Traverse the public PinnedRoot read_page graph in order for multiple published generations. Compare full entries and bounded binary-key ranges with a separate BTreeMap per generation, including internal separator entries and empty ranges. Check old snapshots after subsequent publications and after writer drop, and verify reopen after the last snapshot is dropped. Use bounded workloads and preserve the existing ownership contract. No engine changes.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_117_btree_pinned_range_graphs.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap oracle where applicable. Run full offline Rust and Python suites. Record actual results and report limitations honestly.
