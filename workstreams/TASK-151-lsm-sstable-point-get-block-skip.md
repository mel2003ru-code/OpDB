# TASK-151 — M6 LSM SSTable point get: skip decoding the whole block when the key is absent

## Goal
SsTable::get currently decodes the entire data block that may contain the key and then linearly scans it, so a miss on a large block pays full decode cost. Add a bounded, format-preserving fast path that reads only the block header and entry framing to decide presence, falling back to the existing full decode whenever framing is unexpected or the block is corrupt. No on-disk format, public API, or trust model changes.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/sstable.rs. Add only rust/opdb-core/tests/task_151_lsm_sstable_point_get_block_skip.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add an integration test in rust/opdb-core/tests that, through public APIs only (write_sstable, SsTable::open, SsTable::get), asserts: (1) get returns Ok(None) for a key below the first key of the table and for a key between two stored keys in the same block, and Ok(Some(Some(v))) for every stored key; (2) get returns Ok(Some(None)) for a stored tombstone key; (3) a block whose bytes are corrupted after the header still yields Err(Error::Corrupt) or Err(Error::BadMagic) rather than a silent miss; (4) results match a reference BTreeMap<Vec<u8>, Option<Vec<u8>>> built from the same entries for a 2000-key table with mixed value sizes. Existing SSTable tests must keep passing.

## Measurement
In the same integration test, build one SSTable of 2000 keys with 256-byte values and time 5000 get calls for absent keys that fall inside populated blocks, using std::time::Instant. Record the elapsed nanoseconds per lookup and assert the fast path performs no full block decode by checking that the measured per-lookup time is below a generous fixed ceiling (for example 50 microseconds) on the test machine; report the observed value in the test output.

Run full offline Rust and Python suites. Record raw evidence and limits.
