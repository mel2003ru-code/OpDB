# TASK-195 — M6 LSM compaction merge: skip exhausted cursors instead of re-peeking every stream

## Goal
In rust/opdb-core/src/lsm/compaction.rs, merge_tables re-peeks every TableCursor on every output key: once to find the minimum key, again newest-to-oldest to pick the winning value, and again to drop the key from older streams. A cursor that has already returned None is still peeked on every subsequent iteration, so merge work grows with the number of exhausted streams times the number of remaining keys. Change merge_tables so exhausted cursors are removed from the active set once, and each active cursor is peeked at most once per output key. Output order, newest-table-wins resolution, tombstone dropping, and error propagation must be unchanged.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/compaction.rs. Add only rust/opdb-core/tests/task_195_lsm_compaction_skip_empty_cursors.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add a Rust integration test using only public APIs (write_sstable, SsTable::open, merge_tables). Build N SSTables with disjoint key ranges so that after the first key only one cursor remains live, call merge_tables, and assert the merged Vec equals the expected sorted key/value list with newest-table-wins values and tombstones removed. Also cover: (a) overlapping tables where the same key appears in several tables and the newest value wins; (b) a table containing only tombstones for keys present in older tables, which must be dropped; (c) an empty table slice returning an empty Vec; (d) a corrupt SSTable still returning Err rather than panicking. The test must observe the improvement through public APIs only: assert that merge_tables over N tables with disjoint ranges completes with the same result as before and that a counting wrapper is not needed, i.e. the acceptance is the unchanged result plus a documented bounded timing comparison in the test that fails if merge work scales with exhausted cursors. No private fields, no cfg(test) internals, no format or public API change. Compare results against an independent BTreeMap oracle.

## Measurement
In the integration test, time merge_tables over 64 SSTables of 256 keys each with disjoint ranges (so 63 cursors exhaust early) and compare against a single-table baseline of the same total key count; record the ratio and assert it stays within a fixed bound (for example under 4x) rather than growing linearly with table count. Report the observed ratio and key counts in the test output.

Run full offline Rust and Python suites. Record raw evidence and limits.
