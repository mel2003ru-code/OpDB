# TASK-156 — M6 LSM SSTable iter_all: reuse cached blocks instead of re-reading every block

## Goal
In rust/opdb-core/src/lsm/sstable.rs, SsTable::iter_all currently walks every block index and calls cached_block(i) for each block, so a full-table iteration re-reads and re-decodes blocks that are already resident in the block cache. Change iter_all so that blocks already present in the cache are served from the cache without a new file read, while preserving the existing entry-count validation and the exact returned entry sequence. Do not change the on-disk SSTable format, the public API, or the cache budget semantics.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/sstable.rs. Add only rust/opdb-core/tests/task_156_lsm_sstable_iter_all_block_cache.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add a Rust integration test using only public APIs (Db::open, Db::put, Db::flush, Db::compact, SsTable::open, SsTable::configure_block_cache, SsTable::block_cache_stats, SsTable::get, SsTable::iter_all). Build an SSTable with enough entries to span multiple blocks, configure a block cache large enough to hold all blocks, and warm it with point gets covering every block. Record block_cache_stats (hits, misses) and then call iter_all. Assert: (1) iter_all returns exactly the same Vec<Entry> as a fresh SsTable::open with no cache, in the same order, including tombstones; (2) the miss count does not increase during iter_all, i.e. no block is re-read from disk; (3) a second iter_all call also adds zero misses; (4) with a zero-byte cache budget, iter_all still returns the identical entries and the miss count increases by exactly the number of blocks; (5) a table whose entry count does not match the footer still yields Error::Corrupt from iter_all. Keep the existing BTreeMap-based scan_all behavior unchanged.

## Measurement
From the new integration test, read SsTable::block_cache_stats() before and after iter_all on a multi-block table with a fully warmed cache: the delta in misses must be 0, versus the current implementation which adds one miss per block. Also assert entry equality against an uncached open and the exact miss delta equal to the block count when the cache budget is 0.

Run full offline Rust and Python suites. Record raw evidence and limits.
