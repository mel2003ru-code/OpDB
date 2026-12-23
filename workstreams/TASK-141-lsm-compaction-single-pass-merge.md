# TASK-141 — M6 LSM compaction: single-pass k-way merge instead of BTreeMap materialization

## Goal
Replace the BTreeMap<Vec<u8>, Option<Vec<u8>>> materialization in lsm::compaction::merge_tables with a single-pass k-way merge over per-table sorted iterators, so compaction memory is O(tables) cursors plus the output vector rather than O(distinct keys). Keep the public signature merge_tables(tables: &[&SsTable]) -> Result<Vec<(Vec<u8>, Vec<u8>)>> and its semantics unchanged: newest table wins on duplicate keys, tombstones (None) suppress older values and are dropped from the output, output is strictly ascending by key, and any table read error is returned rather than swallowed. Do not change the SSTable, WAL, or manifest disk formats, the Db public API, or the trust model.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/compaction.rs. Add only rust/opdb-core/tests/task_141_lsm_compaction_single_pass_merge.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
merge_tables keeps its exact signature and returns the same Vec<(Vec<u8>, Vec<u8>)> as today for every input: newest-table-wins on duplicate keys, tombstones dropped, strictly ascending keys, and errors from any table propagated. Implementation must not build a BTreeMap over all keys; it must merge per-table sorted streams with a bounded cursor set. Integration tests through public APIs (Db::open, put, flush, compact, table_count, try_get, scan_all, scan_limit) must cover: (1) overlapping tables with duplicate keys where the newest value wins; (2) a tombstone in a newer table hiding an older value and disappearing from output; (3) a tombstone in the oldest table with no older value; (4) empty table list and a single table; (5) many tables (>= 8) with interleaved keys; (6) a corrupt SSTable among the inputs causing compact() to return Err and the Db to fail closed rather than publish a partial merge; (7) post-compaction reopen via Db::open returning identical scan_all results. No private fields or cfg(test) internals may be required by the tests.

## Measurement
From a new Rust integration test using only public APIs, record merge_tables output equality against a reference BTreeMap fold over the same tables for the cases above, and record peak resident growth during compact() over N tables with K distinct keys (e.g. N=8, K=20000) via a bounded allocation counter or process RSS delta sampled before and after compact(); the single-pass merge must show strictly lower peak growth than the BTreeMap baseline while producing byte-identical output. Also assert compact() wall time does not regress by more than 10% on the same workload.

Run full offline Rust and Python suites. Record raw evidence and limits.
