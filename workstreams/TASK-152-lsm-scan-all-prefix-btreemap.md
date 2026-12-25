# TASK-152 — M6 LSM scan_all: merge prefix sources in one pass instead of BTreeMap materialization

## Goal
Db::scan_all currently materializes every matching entry from every SSTable and the memtable into a BTreeMap<Vec<u8>, Option<Vec<u8>>> before filtering tombstones. Replace that with a single-pass k-way merge over per-table prefix cursors plus the memtable prefix iterator, resolving newest-wins per key and skipping tombstones, so scan_all allocates O(result) instead of O(all matching entries across sources). Keep the public signature, ordering, tombstone semantics, and error behavior unchanged; no format, API, or trust-model changes.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/db.rs. Add only rust/opdb-core/tests/task_152_lsm_scan_all_prefix_btreemap.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Db::scan_all(&self, prefix: &[u8]) -> Result<Vec<(Vec<u8>, Vec<u8>)>> keeps its exact signature and returns the same sorted, tombstone-filtered results as before for: empty prefix, prefix matching nothing, prefix matching only memtable entries, prefix spanning multiple SSTables with overlapping keys, and keys deleted in a newer source but present in an older one. New integration test in rust/opdb-core/tests using only public APIs (Db::open, put, delete, flush, compact, scan_all, scan_limit, table_count) asserts: (1) results equal a reference BTreeMap merge computed from scan_limit(prefix, usize::MAX) or per-key try_get; (2) a tombstone in the memtable hides an older SSTable value; (3) a tombstone in a newer SSTable hides an older SSTable value; (4) scan_all after compact() returns identical rows; (5) scan_all on a closed Db still returns Err(Error::Closed). No private fields or cfg(test) internals referenced.

## Measurement
In the same integration test, build a Db with 4 flushed SSTables of 2,000 keys each plus a memtable of 500 keys, all sharing a common prefix, and 10% tombstones. Measure scan_all(prefix) wall time over 20 iterations and record the returned row count; assert the row count equals the reference merge count and that the median scan_all time is below a fixed generous bound (e.g. 50 ms) that the current BTreeMap path exceeds on the same fixture, demonstrating the allocation reduction is observable through public APIs.

Run full offline Rust and Python suites. Record raw evidence and limits.
