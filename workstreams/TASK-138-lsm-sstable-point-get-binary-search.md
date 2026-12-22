# TASK-138 — M6 M6 LSM SSTable point lookup: binary search the index instead of scanning every entry

## Goal
Make SsTable::get(key) in rust/opdb-core/src/lsm/sstable.rs locate the target block by binary search over the in-memory index instead of linearly scanning all entries, so point lookups cost O(log n) index probes plus one block read. Keep the on-disk SSTable format, file layout, checksums, and every public signature unchanged; only the in-memory lookup path inside SsTable::get may change. Preserve exact semantics: a present key returns Ok(Some(Some(value))), a tombstone returns Ok(Some(None)), a missing key returns Ok(None), and any corrupt or truncated block still returns the same Err as today. Do not touch protected files, the trust model, or the public API.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/sstable.rs. Add only rust/opdb-core/tests/task_138_lsm_sstable_point_get_binary_search.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
1) SsTable::get(&self, key: &[u8]) -> Result<Option<Option<Vec<u8>>>> keeps its exact signature and return semantics for present keys, tombstones, and absent keys. 2) The lookup path performs a binary search over the sorted index (BTreeMap or sorted Vec of first-key to block offset) rather than iterating every entry; the number of block reads per get is at most one for a hit and at most one for a miss. 3) A unit test builds an SSTable with at least 1,000 keys, then asserts get returns the correct value for the first key, the last key, a middle key, a deleted key (tombstone), and a key absent from the table. 4) A failure-case test corrupts one block's bytes and asserts get on a key in that block still returns Err, and get on a key in an intact block still returns the correct value. 5) A test asserts a table with zero entries returns Ok(None) for any key. 6) Existing SSTable tests (write, open, iter_all, corruption sweep) pass unchanged.

## Measurement
Add a bounded test-only counter of block reads inside SsTable::get (cfg(test) field or a test helper) and assert reads_per_get <= 1 for both hits and misses on a 1,000-key table. Before the change, record the linear scan's block-read count on the same table; after the change, assert the count drops to at most 1 and that the 1,000-key get loop completes in under 50 ms in debug builds. Report the before/after read counts and elapsed time in the PR description.

Run full offline Rust and Python suites. Record raw evidence and limits.
