# TASK-187 — M6 Persistent B-tree batch: report pages read per batch

## Goal
PersistentBTree::batch and batch_with_hook return only the number of applied mutations, so callers cannot observe how many pages a batch read. Add a public page-count-reporting batch entry point that returns the applied count together with the number of pages read while validating and applying the batch, reusing the existing single-pass batch path so the count is produced without a second traversal. Keep batch and batch_with_hook behavior, error semantics, poisoning rules, and the on-disk format unchanged.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_187_btree_persistent_batch_page_count.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add a public method on PersistentBTree, e.g. pub fn batch_with_page_count(&mut self, ops: &[Mutation]) -> Result<(usize, usize)>, returning (applied_count, pages_read). It must return the same applied count and leave the same committed state as batch for identical ops, and must return the same errors (invalid/duplicate ops, poisoned store, storage failure) with the store poisoned exactly as batch does. pages_read must be 0 for an empty ops slice and must be strictly greater than 0 for a non-empty batch on a non-empty tree; a batch that only touches keys already in the root page must report fewer pages than a batch spanning multiple levels. The count must be observable through public APIs only (no private fields, no cfg(test) internals). Existing batch, batch_with_hook, put, delete, get, entries, and range_with_page_count signatures and results must be unchanged, and a reopen after the new call must show the same entries as after batch. Compare results against an independent BTreeMap oracle.

## Measurement
New Rust integration test in rust/opdb-core/tests using only public APIs: build a PersistentBTree with enough keys to span at least two levels, then run (a) an empty batch expecting (0, 0), (b) a single-key batch on a key present in the root page, (c) a multi-key batch spanning leaves, and (d) a batch containing a duplicate key expecting the same error as batch. Assert applied counts equal batch results, pages_read ordering (b) < (c), pages_read > 0 for non-empty batches, and that entries() after reopen match. Also assert batch_with_page_count and batch produce identical entries and generation for the same op sequence.

Run full offline Rust and Python suites. Record raw evidence and limits.
