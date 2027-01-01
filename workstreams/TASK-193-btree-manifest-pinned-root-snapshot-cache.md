# TASK-193 — M6 Pinned B-tree root snapshot: reuse the parent page cache instead of a fresh reader

## Goal
PinnedRoot::snapshot(index_budget_bytes) currently builds a new page reader for the pinned root, so reads through the snapshot never consult the publisher's configured page cache and pay full decode cost again. Make snapshot reuse the parent's cached page source (sharing the same cache and stats) while keeping the frozen index budget semantics and the existing failure behavior for over-budget indexes. No format, public API, or trust-model change.

## Scope
Existing source allowed: rust/opdb-core/src/btree_manifest.rs. Add only rust/opdb-core/tests/task_193_btree_manifest_pinned_root_snapshot_cache.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add an integration test using only public APIs: create a PersistentBTree, configure_page_cache(CachePolicy::Lru, budget), insert enough keys to span multiple pages, take a PinnedRoot via RootPublisher/PersistentBTree snapshot path, then read the same page ids through the snapshot and the publisher. Assert that page_cache_stats() hit/miss counters advance consistently (snapshot reads of already-cached pages produce hits, not new misses), that snapshot reads return identical DiskPage contents, and that snapshot(index_budget_bytes) still returns the existing error when the frozen index exceeds the budget. Also assert BTreeMap-based cache_config()/cache_stats() reporting is unchanged and that a snapshot taken before a publish still reads the old root pages after the publish.

## Measurement
In the new integration test, record page_cache_stats() before and after N=64 snapshot read_page calls on a warm cache: expect misses delta 0 and hits delta 64 with the shared cache, versus misses delta 64 on the current fresh-reader path. Report the observed hit/miss deltas and the snapshot index_bytes value; the test fails if the snapshot bypasses the configured cache.

Run full offline Rust and Python suites. Record raw evidence and limits.
