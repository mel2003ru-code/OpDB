# TASK-152 — M6 LSM scan_all: skip non-matching SSTable blocks via prefix index

## Goal
Db::scan_all currently calls SsTable::iter_all for every table, decoding every block of every SSTable and filtering keys with starts_with(prefix) afterwards. SsTable already keeps a per-block index of first keys and exposes a prefix_cursor that seeks to the first block that can contain the prefix. Change scan_all to read each SSTable through its prefix cursor so only blocks overlapping the prefix are decoded, while keeping the existing BTreeMap merge semantics (newest table wins, memtable overrides tables, tombstones dropped) and the same public signature and error behavior. Do not change the on-disk SSTable format, manifest, WAL, or any public API.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/db.rs. Add only rust/opdb-core/tests/task_152_lsm_scan_all_prefix_skip.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Db::scan_all(&self, prefix: &[u8]) -> Result<Vec<(Vec<u8>, Vec<u8>)>> keeps its exact signature and result ordering. Implementation must not call SsTable::iter_all; each table is scanned via SsTable::prefix_cursor and the merged output is still assembled in a BTreeMap<Vec<u8>, Option<Vec<u8>>> so duplicate keys across tables and the memtable resolve newest-wins and tombstones are filtered out. A new Rust integration test using only public APIs (Db::open, put, delete, flush, compact, scan_all, table_count) must show: (1) with several flushed SSTables of many blocks each and a prefix present in only one narrow key range, scan_all returns exactly the same rows as a full scan filtered by starts_with; (2) an empty prefix returns all live rows; (3) a prefix matching no key returns an empty vector; (4) a deleted key under the prefix is absent even when an older table still holds it; (5) a corrupt block outside the prefix range does not make scan_all fail, while a corrupt block inside the prefix range still returns an error. Existing LSM tests must continue to pass.

## Measurement
In the integration test, build a Db with at least 4 flushed SSTables, each holding enough entries to span multiple blocks, and a prefix that matches keys in only one table. Measure the number of decoded blocks by comparing SsTable::block_cache_stats() misses (public API) before and after scan_all on a fresh Db with a zero block cache budget, or by timing repeated scan_all calls on a large table set. Assert the block-miss count for the narrow prefix is strictly less than the count for an empty prefix scan over the same tables, and that returned rows are identical to the filtered full scan. Record the two counts and the row counts in the test output.

Run full offline Rust and Python suites. Record raw evidence and limits.
