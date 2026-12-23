# TASK-140 — M6 LSM SSTable point lookup: binary search the index instead of scanning every entry

## Goal
Make SsTable::get in rust/opdb-core/src/lsm/sstable.rs locate a key by binary search over the table's sorted index rather than reading and comparing every entry. The on-disk format, public signatures, and error behavior must stay unchanged. A lookup for a missing key or a key outside the table's range must still return Ok(None) without reading the whole file, and a corrupt or truncated table must still fail closed with the same error kind as today.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/sstable.rs. Add only rust/opdb-core/tests/task_140_lsm_sstable_point_get_binary_search.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
In rust/opdb-core/src/lsm/sstable.rs, SsTable::get(&self, key: &[u8]) -> Result<Option<Option<Vec<u8>>>> keeps its exact signature and semantics: Ok(Some(Some(v))) for a live key, Ok(Some(None)) for a tombstone, Ok(None) for an absent key. The lookup must not scan all entries: for a table of N entries it must perform O(log N) index probes and read at most one data entry. The index may be held in memory as a BTreeMap<Vec<u8>, u64> or a sorted Vec built once in SsTable::open; if a BTreeMap is used, open must still reject unsorted or duplicate keys exactly as before. Keys below the first or above the last entry return Ok(None) with zero data reads. Corrupt length, checksum, or truncated index/data bytes still return Err. Existing tests for write_sstable, SsTable::open, get, and iter_all must pass unchanged, and new tests must cover: empty table, single entry, first/middle/last key, missing key between entries, tombstone hit, and a byte-flipped data block.

## Measurement
Add a #[cfg(test)] counter of entry comparisons or data reads inside SsTable::get. On a table of 10,000 entries, assert the counter is at most 20 for a hit and at most 20 for a miss, versus 10,000 for the current linear scan. Also assert that a key below the minimum and a key above the maximum each perform zero data reads. Run cargo test -p opdb-core lsm::sstable and record the before/after comparison counts in the task notes.

Run full offline Rust and Python suites. Record raw evidence and limits.
