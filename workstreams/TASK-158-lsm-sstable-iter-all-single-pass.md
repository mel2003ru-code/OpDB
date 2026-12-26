# TASK-158 — M6 LSM SSTable iter_all: single-pass block scan without per-block cache re-lookup

## Goal
SsTable::iter_all currently calls cached_block(i) for every block index, so each block is looked up in the block cache, decoded, and then re-admitted even when the cache budget is zero or the table is scanned once. Change iter_all to walk blocks 0..index.len() in one sequential pass, reading each block exactly once and admitting it to the cache only when the cache budget is non-zero, while preserving the existing entry-count corruption check and the exact returned Vec<Entry> order. No public signature, on-disk format, or cache policy changes.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/sstable.rs. Add only rust/opdb-core/tests/task_158_lsm_sstable_iter_all_single_pass.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Integration tests through public APIs only (write_sstable, SsTable::open, configure_block_cache, block_cache_stats, iter_all, get): (1) iter_all on a multi-block table returns the same Vec<Entry> as a BTreeMap oracle built from the written entries, in strictly increasing key order, including tombstone entries with None values. (2) With configure_block_cache(0), iter_all returns the full entry set and block_cache_stats reports zero hits and zero misses, proving no cache traffic on a cold scan. (3) With a non-zero budget, a second iter_all after the first reports hits equal to the block count and zero new misses. (4) A table whose footer entry count disagrees with the decoded block entries still returns Error::Corrupt from iter_all. (5) iter_all on an empty table returns an empty Vec and does not error.

## Measurement
New Rust integration test in rust/opdb-core/tests using only public SsTable APIs. Build a table of at least 8 blocks via write_sstable, then assert: iter_all output equals the BTreeMap oracle; block_cache_stats before/after iter_all with budget 0 shows (0,0); with a non-zero budget the second iter_all shows hits == block count and misses unchanged; a truncated or count-mismatched table yields Error::Corrupt. Record the observed hit/miss counters and entry counts as the measurable signal; no private fields or cfg(test) hooks are used.

Run full offline Rust and Python suites. Record raw evidence and limits.
