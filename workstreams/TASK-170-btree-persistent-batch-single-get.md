# TASK-170 — M6 Persistent B-tree batch: skip per-key point lookups for put-only batches

## Goal
PersistentBTree::batch_with_hook currently resolves the previous value of every key by walking the tree before writing, so a put-only batch of N keys performs N root-to-leaf traversals that are discarded. Change the batch path so that, when every operation in the batch is a Put, the old-value lookups are skipped and the batch is applied in one copy-on-write pass, while the returned count and the on-disk result stay identical. Batches containing any Delete must keep the existing lookup behavior so delete return values and no-op deletes are unchanged.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_170_btree_persistent_batch_single_get.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add a Rust integration test using only public APIs (PersistentBTree::create, batch, get, entries, generation, open). (1) A put-only batch of 200 distinct keys returns the same committed_len as before the change, and after reopen entries() equals the expected sorted BTreeMap contents. (2) Overwriting existing keys in a put-only batch still returns the correct count and leaves exactly one value per key. (3) A mixed batch with Put and Delete still returns the correct count and deletes the requested keys. (4) A batch containing a Delete of an absent key remains a no-op for that key. (5) An empty batch returns the current committed_len and does not bump generation. (6) A batch with an oversized record still fails with RecordTooLarge and leaves the tree unchanged.

## Measurement
In the integration test, configure the page cache with a small budget and read page_cache_stats() before and after a put-only batch of 200 keys on a tree that already holds 200 keys. Record page_file_reads and misses; the change must reduce page_file_reads for the put-only batch versus the pre-change baseline, while the mixed batch with deletes keeps its current read count. Also assert generation increases by exactly one per successful batch and that entries() after reopen matches the expected BTreeMap.

Run full offline Rust and Python suites. Record raw evidence and limits.
