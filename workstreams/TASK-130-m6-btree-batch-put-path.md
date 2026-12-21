# TASK-130 — M6 M6 B-tree batch put: one path copy per batch instead of per key

## Goal
Make PersistentBTree::batch apply a run of consecutive Mutation::Put operations with a single copy-on-write path per distinct leaf instead of one full root-to-leaf copy per key. Keep the existing public signatures, on-disk page format, manifest publication rules and error behavior unchanged. A batch that touches k distinct leaves must publish at most one new page per touched leaf plus one per touched internal node, and must never publish a page for a leaf that no key in the batch reaches. Deletes, mixed batches and batches that fail validation must behave exactly as today.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_130_m6_btree_batch_put_path.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add unit tests in rust/opdb-core/src/btree_persistent.rs that build a store of at least 2000 keys so the tree has depth >= 3, then compare PersistentBTree::batch against an independent BTreeMap<Vec<u8>, Vec<u8>> oracle after every batch: entries(), get() for every key, and range() over the full key space must match the oracle exactly. Cover: (1) a batch of 64 puts that all land in one leaf, asserting the published page count is <= depth + 1 and strictly less than the count for 64 separate put() calls; (2) a batch spanning several leaves, asserting one new page per touched leaf; (3) a batch with duplicate keys, where the last value wins and the oracle agrees; (4) a batch mixing Put and Delete on the same key; (5) a batch that fails validation (empty key or oversized value) leaving generation(), entries() and page count unchanged. Reopen the store after each case and assert entries() still equals the oracle. All existing tests must keep passing.

## Measurement
Record, in the test output, the number of pages published by batch() versus the same operations applied as individual put() calls for the 64-key single-leaf case and the multi-leaf case. The improvement is confirmed when the single-leaf batch publishes at most depth + 1 pages and the multi-leaf batch publishes at most one page per touched leaf, with both counts strictly below the per-key baseline. If the batch publishes more pages than the baseline, or the oracle comparison fails on any case, the change is rejected.

Run full offline Rust and Python suites. Record raw evidence and limits.
