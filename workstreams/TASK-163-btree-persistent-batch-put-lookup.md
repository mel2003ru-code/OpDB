# TASK-163 — M6 B-tree batch: skip per-key get lookups for put-only batches

## Goal
PersistentBTree::batch_with_hook currently resolves the previous value of every Put by calling get() per key before the copy-on-write path runs, so a put-only batch of N keys performs N extra root-to-leaf traversals and page reads. Add an internal put-only fast path that applies the batch in one copy-on-write pass without per-key get() calls, while keeping the returned count, the published generation, and the existing single-replacement fast path unchanged.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_163_btree_persistent_batch_put_lookup.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add a Rust integration test using only public APIs (PersistentBTree::create, configure_page_cache, batch, batch_with_hook, get, entries, generation, page_cache_stats). Build a tree with at least 200 keys so it has multiple pages, then run a put-only batch of 50 new keys with CachePolicy::Lru and a cache budget large enough to hold the tree. Assert: (1) batch returns the new committed length; (2) every key reads back with get; (3) entries() is sorted and contains no duplicates; (4) generation increases by exactly 1; (5) page_cache_stats().page_file_reads for the batch call is strictly less than the count observed for the same batch on the current per-key get path, and no more than the number of pages touched by one root-to-leaf walk per distinct leaf. Also assert failure cases: a batch containing a key or value too large for a page returns PersistentError::RecordTooLarge and leaves generation, entries, and get results unchanged; a batch mixing Put and Delete still returns the correct count and final values; an empty batch returns the current length and does not change generation. Compare results against an independent BTreeMap oracle.

## Measurement
In the new integration test, record page_cache_stats().page_file_reads before and after a 50-key put-only batch on a multi-page tree with a warm LRU cache, and compare against the same batch executed through the existing per-key get path. The improvement is confirmed when the put-only batch performs strictly fewer page file reads and the resulting entries, generation, and returned length are identical.

Run full offline Rust and Python suites. Record raw evidence and limits.
