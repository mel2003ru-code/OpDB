# TASK-145 — M6 M6 B-tree batch: copy-on-write path for inserts and deletes

## Goal
PersistentBTree::batch currently keeps the verified disk/manifest commit protocol but only has a copy-on-write fast path for a single replacement of an existing key; inserts, deletes and multi-op batches fall back to the full-tree builder, rewriting every page on each commit. Add a copy-on-write path in PersistentBTree::batch that, for a batch of inserts and deletes, allocates new page ids only for the modified leaf pages and their ancestors, reuses all untouched pages, and publishes them through the existing RootPublisher::publish protocol. The on-disk page format, manifest format, public API and trust model must not change. If the batch cannot be planned safely (for example a page would exceed the encoded size limit), return the existing error without writing any page or manifest bytes.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_145_btree_batch_insert_cow_path.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
In a new Rust integration test using only public APIs (PersistentBTree::create, batch, get, entries, range, generation, open, page_cache_stats): (1) after inserting N=200 keys one per batch, the page file length grows by at most 4 pages per commit on average, and a single-key insert into an existing tree appends at most depth+1 pages, measured as (file_len_after - file_len_before) / PAGE_SIZE; (2) a batch of 50 inserts followed by a batch of 25 deletes leaves get/entries/range identical to a BTreeMap reference model; (3) reopening the tree with PersistentBTree::open returns the same entries and generation; (4) a batch containing a record too large to encode returns PersistentError::RecordTooLarge and leaves generation, entries and page file length unchanged; (5) a batch with duplicate keys applies the last operation for each key, matching the BTreeMap reference; (6) an empty batch returns the committed length and appends no pages.

## Measurement
The integration test records std::fs::metadata(page_path).len() before and after each batch and divides the delta by PAGE_SIZE to count appended pages. It asserts the per-commit append bound for single-key inserts and the average bound over 200 sequential inserts, and asserts zero appended pages for the rejected oversized batch and the empty batch. Correctness is checked by comparing PersistentBTree::entries and range output against a BTreeMap<Vec<u8>, Vec<u8>> reference after each phase and after reopen.

Run full offline Rust and Python suites. Record raw evidence and limits.
