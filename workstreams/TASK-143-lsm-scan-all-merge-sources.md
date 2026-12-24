# TASK-143 — M6 LSM scan_all: merge SSTable and memtable sources in one pass instead of BTreeMap materialization

## Goal
Db::scan_all currently materializes every matching entry from every SSTable and the memtable into a BTreeMap<Vec<u8>, Option<Vec<u8>>>, then filters tombstones. Replace that with a single-pass k-way merge over per-table prefix cursors plus the memtable prefix iterator, emitting keys in ascending order with newest-source-wins and dropping tombstones, so scan_all allocates only the returned rows plus one pending entry per source. Keep the public signature, prefix semantics, tombstone shadowing, and error behavior unchanged; no format, API, or trust-model change.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/db.rs. Add only rust/opdb-core/tests/task_143_lsm_scan_all_merge_sources.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Integration test through public Db APIs only (open, put, delete, write_batch, flush, compact, scan_all, scan_limit, try_get). (1) Equivalence: for a seeded multi-table database with overlapping keys, tombstones in newer tables and the memtable, and keys outside the prefix, scan_all(prefix) returns exactly the same Vec<(Vec<u8>, Vec<u8>)> as a reference BTreeMap<Vec<u8>, Option<Vec<u8>>> built from scan_limit(prefix, usize::MAX) plus try_get, in strictly ascending key order, with no tombstoned key present. (2) Empty prefix, prefix matching nothing, and prefix equal to a full key all return the expected rows. (3) A key deleted in the memtable but present in an older SSTable is absent from scan_all. (4) After close(), scan_all returns Err(Error::Closed). (5) A corrupt listed SSTable still makes scan_all return Err rather than a partial result. (6) scan_all output equals scan_limit(prefix, usize::MAX) for the same database.

## Measurement
In the new integration test, build a database with 4 flushed SSTables of 2,000 keys each with 50% overlapping keys and 10% tombstones, plus 500 memtable writes. Measure scan_all(prefix) wall time and returned row count over 20 repetitions, and record the peak resident allocation delta via a counting global allocator in the test binary. Assert the returned rows equal the reference BTreeMap result and that peak allocation during scan_all is below the sum of all matching source entries (i.e. no full materialization), and report median time and allocation bytes in the test output.

Run full offline Rust and Python suites. Record raw evidence and limits.
