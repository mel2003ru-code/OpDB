# TASK-176 — M6 Verify single-pass k-way merge avoids full BTreeMap materialization

## Goal
Confirm that merge_tables in lsm/compaction.rs streams keys from all SSTable cursors without allocating a BTreeMap, and measure the page-cache footprint of the streaming scan versus a materialized sort.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/compaction.rs. Add only rust/opdb-core/tests/task_176_lsm_compaction_single_pass_merge_verify.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
BTreeMap<&mut TableCursor<'_>, Option<Vec<u8>>> is never allocated during merge_tables; every key advance is driven by cursor.peek() and cursor.next_entry() calls only.

## Measurement
Wall-clock time and page-cache miss count for merge_tables over 100k-key input across 3 SSTables, compared against a baseline that materializes into a BTreeMap before draining.

Run full offline Rust and Python suites. Record raw evidence and limits.
