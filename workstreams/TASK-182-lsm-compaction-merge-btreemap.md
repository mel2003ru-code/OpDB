# TASK-182 — M6 LSM compaction merge: single-pass k-way merge without BTreeMap materialization

## Goal
lsm/compaction.rs merge_tables currently materializes merged output through a BTreeMap keyed by Vec<u8> before returning sorted entries, adding per-key allocation and tree insertion cost on top of the cursor scan. Replace the materialization with a single-pass k-way merge over the existing TableCursor streams that emits entries in key order directly into the output Vec, preserving newest-table-wins semantics, tombstone dropping, and the existing error behavior on corrupt tables. No public API, on-disk format, or trust model changes.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/compaction.rs. Add only rust/opdb-core/tests/task_182_lsm_compaction_merge_btreemap.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
merge_tables keeps its exact signature and returns the same Vec<(Vec<u8>, Vec<u8>)> as before for all inputs. A new Rust integration test in rust/opdb-core/tests builds SSTables via write_sstable and asserts: (1) overlapping keys across three tables resolve to the newest table's value; (2) a tombstone in the newest table suppresses older values and is absent from output; (3) output keys are strictly increasing with no duplicates; (4) an empty table slice returns an empty Vec; (5) a corrupt table still returns Err. The implementation must not construct a BTreeMap or any other ordered map in merge_tables; the merge must advance cursors in one pass and drop each key from all streams that hold it.

## Measurement
Integration test measures merge_tables wall time and allocation count (via a counting global allocator in the test binary) for 3 tables x 20,000 keys with 50% overlap, comparing the new single-pass merge against a test-local reference that materializes a BTreeMap. Acceptance: new path performs strictly fewer allocations than the BTreeMap reference and is not slower on the same input; both produce byte-identical output. Failure cases: empty input, single table, all-tombstone input, and corrupt table must behave as specified.

Run full offline Rust and Python suites. Record raw evidence and limits.
