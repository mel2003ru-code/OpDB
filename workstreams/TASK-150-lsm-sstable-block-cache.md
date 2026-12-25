# TASK-150 — M6 M6 LSM SSTable block cache: reuse decoded blocks across point gets

## Goal
SsTable::get and iter_all re-read and re-decode the same data block from disk on every call, and SsTable::open keeps only the index in memory. Add a bounded, opt-in decoded-block cache inside SsTable (no format, manifest, WAL or public signature changes) so repeated point lookups and scans over a hot block set stop issuing file reads. The cache must be bounded by a byte budget, must never serve a block whose bytes fail the existing CRC/length validation, and must be invalidated or bypassed when a read fails. Default behavior with no cache configured must be byte-for-byte identical to today.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/sstable.rs. Add only rust/opdb-core/tests/task_150_lsm_sstable_block_cache.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add a public method on SsTable, e.g. `pub fn configure_block_cache(&mut self, budget_bytes: usize) -> Result<()>`, storing decoded blocks keyed by block index in a BTreeMap<u32, Vec<Entry>> with a running byte total; evict lowest-index entries (or LRU) when the total exceeds budget_bytes, and treat budget_bytes == 0 as disabled. `get` and `iter_all` consult the cache before `read_block` and admit validated blocks after a successful read; a block that fails CRC or entry-count validation is never admitted and the error is returned unchanged. A new integration test in rust/opdb-core/tests must, through public APIs only (write_sstable, SsTable::open, get, iter_all, configure_block_cache), assert: (1) with cache disabled, repeated get on the same key returns identical results and the same error for a corrupted block; (2) with a budget covering the hot blocks, 1000 repeated gets over 8 keys return the same values as the uncached run; (3) with a budget smaller than the table, results still match the uncached run exactly (eviction correctness); (4) after corrupting a block byte on disk, a fresh open with cache enabled still returns Error::Corrupt rather than a stale cached value.

## Measurement
The integration test measures observable work through public APIs: it counts file reads by wrapping the SSTable path in a temp dir and comparing elapsed time and/or by asserting that a cached run over N repeated gets completes with the same results while a counter of read_block calls (exposed only via a public stats accessor such as `pub fn block_cache_stats(&self) -> (u64, u64)` returning hits and misses) shows hits > 0 and misses bounded by the number of distinct blocks. Pass criterion: cached hits > 0, misses <= distinct blocks touched, and all returned values and errors identical to the uncached baseline.

Run full offline Rust and Python suites. Record raw evidence and limits.
