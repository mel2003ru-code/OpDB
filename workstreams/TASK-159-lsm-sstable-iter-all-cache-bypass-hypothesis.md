# TASK-159 — M6 LSM SSTable iter_all: falsifiable hypothesis on per-block cache lookup cost

## Goal
Test whether SsTable::iter_all pays a measurable per-block cache lookup cost that a single-pass block scan would avoid. On the verified base, iter_all calls cached_block(i) for every block, and cached_block performs a cache lookup, a miss, a read, and an admit per block. Hypothesis: with a block cache configured large enough to hold the whole table, a second iter_all over the same SsTable shows zero additional misses and identical output, so any remaining cost is per-block lookup overhead rather than I/O. The experiment must be bounded and must not change the on-disk format, public API, or trust model.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_159_lsm_sstable_iter_all_cache_bypass_hypothesis.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add one Rust integration test using only public APIs (SsTable::open, configure_block_cache, block_cache_stats, iter_all, write_sstable). Build a table with enough entries to span at least 8 blocks. Record (hits, misses) before and after a first iter_all, then after a second iter_all. Assert: (1) output of both iter_all calls is identical and equals a BTreeMap oracle built from the written entries; (2) the second call adds zero misses when the cache budget covers the table; (3) the second call adds hits equal to the block count, proving every block is served from cache. Failure cases: a table with a cache budget of 0 must still return correct entries with misses equal to the block count; a corrupted block must still surface an error from iter_all rather than a silent partial result. If the second call shows nonzero misses, the hypothesis is falsified and the test must report that explicitly.

## Measurement
Observable only through public APIs: block_cache_stats() deltas (hits, misses) across first and second iter_all, plus equality of iter_all output against a BTreeMap oracle. Report three integers per run: first-call misses, second-call misses, second-call hits, and the block count derived from table length. Pass criterion: second-call misses == 0 and second-call hits == block count with a full-table budget; fail criterion: any nonzero second-call miss or any oracle mismatch.

Run full offline Rust and Python suites. Record raw evidence and limits.
