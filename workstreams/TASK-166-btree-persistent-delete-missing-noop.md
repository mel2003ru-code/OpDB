# TASK-166 — M6 Persistent B-tree delete of an absent key skips the write path

## Goal
PersistentBTree::delete currently calls get(key) and, when the key is absent, returns Ok(None) without writing, but when the key is present it performs a second full point lookup inside batch() before publishing. Make delete resolve the old value and the mutation in one traversal so a present-key delete costs one root-to-leaf walk instead of two, while an absent-key delete still performs no publication and leaves generation() unchanged. Keep the public signature, on-disk format, and failure semantics identical.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_166_btree_persistent_delete_missing_noop.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add an integration test using only public APIs (PersistentBTree::create, put, delete, get, generation, entries, range_with_page_count, configure_page_cache, page_cache_stats). Assert: (1) delete of an absent key returns Ok(None), leaves generation() unchanged, and leaves entries() identical; (2) delete of a present key returns Ok(Some(old_value)), removes the key, and increments generation() by exactly 1; (3) a delete batch mixing present and absent keys returns the committed row count and matches a BTreeMap reference model over the same operations; (4) after a delete, reopening the store yields the same entries and generation. Measure page reads via page_cache_stats() with a zero-byte cache budget: a present-key delete must not read the root page more than once per level, i.e. total page_file_reads for one delete must not exceed the depth observed for a single get on the same tree.

## Measurement
Integration test with a zero-byte page cache budget records page_cache_stats().page_file_reads before and after one delete of an existing key and after one get of the same key on a tree of at least 200 keys. Baseline (current code) shows delete reads strictly more pages than get because of the duplicate lookup; the change must make delete page reads equal to get page reads. Also assert absent-key delete adds zero page_file_reads and zero generation change.

Run full offline Rust and Python suites. Record raw evidence and limits.
