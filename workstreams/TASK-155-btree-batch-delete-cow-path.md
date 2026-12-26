# TASK-155 — M6 M6 B-tree batch: copy-on-write path for delete-only batches

## Goal
PersistentBTree::batch_with_hook currently has a COW fast path only for a single existing-key Put; every delete (and any multi-op batch) falls back to the full-tree rebuild that rewrites all pages. Add a bounded COW path for delete-only batches: validate all ops first, plan the affected leaf-to-root paths, and publish only the modified nodes plus ancestors, preserving the existing disk/manifest commit protocol, generation checks, and fail-closed behavior. No format, public API, or trust-model change.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_155_btree_batch_delete_cow_path.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
In a new Rust integration test using only public APIs (PersistentBTree::create/open, batch, batch_with_hook, get, entries, generation, page_cache_stats, RootPublisher::open_with_row_count): (1) build a tree with enough keys to span multiple leaves; (2) record generation and row count, then call batch with a delete-only slice of existing keys and assert the returned committed length, get()==None for each deleted key, entries() equals the expected BTreeMap-derived remaining set, generation increments by exactly one, and reopen via open() yields identical rows; (3) assert the COW path is taken by observing that page_cache_stats().page_file_reads during the batch is bounded by the number of modified nodes plus ancestors rather than the full tree page count, and that a batch deleting a key absent from the tree is a no-op returning the same committed length with unchanged generation; (4) failure cases: a delete-only batch containing a key that does not exist plus one that does must leave the tree unchanged on error, a batch with an oversized key must fail validation before any page is appended (generation and entries unchanged), and a hook returning an error at CommitBoundary::PagesWritten must leave the previously published root readable and the tree poisoned/failed as today.

## Measurement
Integration test asserts exact observable values: committed length returned by batch, generation delta of 1, entries() equality against a BTreeMap<Vec<u8>,Vec<u8>> model, reopen row equality, and page_file_reads from page_cache_stats() bounded by modified-node count (<= 2 * tree depth + 2) versus the full-tree rebuild baseline measured in the same test on an identical tree.

Run full offline Rust and Python suites. Record raw evidence and limits.
