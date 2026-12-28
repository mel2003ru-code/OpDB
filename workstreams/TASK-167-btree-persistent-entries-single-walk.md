# TASK-167 — M6 Persistent B-tree entries: reuse the validated open row count instead of a second full walk

## Goal
PersistentBTree::open already obtains the committed row count from RootPublisher::open_with_row_count, which runs verify_reachable_with_rows once, and stores it in committed_len. PersistentBTree::entries() ignores that count and performs a second full tree walk via Self::walk, re-reading every reachable page through the page cache. Change entries() to return the same ordered (key, value) pairs while avoiding the redundant traversal when the cached count is trustworthy, and keep the existing poisoning behavior on storage errors. Do not change the on-disk page format, manifest format, public signatures, or trust model.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_167_btree_persistent_entries_single_walk.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add a Rust integration test using only public APIs (PersistentBTree::create, put, delete, batch, entries, range, generation, open, configure_page_cache, page_cache_stats). Build a tree with enough keys to span multiple pages, record entries() output, close, reopen, and assert entries() returns byte-identical ordered pairs and that the reopened tree's entries() call performs no additional page file reads beyond those already counted at open (page_cache_stats().page_file_reads unchanged across the entries() call). Also assert entries() still returns a BTreeMap-equivalent ordering (strictly increasing keys, no duplicates) and that a tree with only deletes and no live keys returns an empty vector. Failure cases: entries() on a poisoned/failed publisher returns an error rather than stale data, and a storage read error during entries() still poisons the tree so later calls fail closed.

## Measurement
From the new integration test, read page_cache_stats().page_file_reads and page_cache_stats().misses immediately after PersistentBTree::open and again after entries() on the same reopened handle; the improvement is confirmed when the delta is zero for a multi-page tree while entries() output matches the pre-close snapshot exactly. A non-zero delta or any output mismatch falsifies the change.

Run full offline Rust and Python suites. Record raw evidence and limits.
