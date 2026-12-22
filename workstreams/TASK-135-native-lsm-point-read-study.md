# TASK-135 — M6 Native LSM point-read study vs SQLite

## Goal
Replan TASK-135 after review rejected a duplicate of blocked TASK-133. Run a bounded native Rust LSM point-read research experiment against SQLite using existing Db::open, write_batch/put, flush, compact, table_count, and get/try_get. Do not optimize memtable apply and make no engine changes. Preserve storage format and public API. A new Rust test may collect native timings and verify every read value against an independent BTreeMap. Specify the SQLite paired comparison protocol separately, with identical datasets, 15 runs, and warm/cold limitations. Make no performance claims before actual measurement.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_135_native_lsm_point_read_study.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
New Rust test under rust/opdb-core/tests/ (or module test) builds a deterministic dataset, loads it via existing public Db API, flushes/compacts to multiple tables, and point-reads keys via get/try_get. Every returned value is checked against an independent BTreeMap oracle; missing keys must return None. Test records native timings only, no assertions on timing. No changes to rust/opdb-core/src/lsm/db.rs, storage format, or public API; no memtable-apply optimization. SQLite comparison is a separate documented protocol, not run inside the Rust test. Report raw numbers and limitations; no claims until measured.

## Measurement
Native: record per-read and total point-read latency for N keys across table_count levels, plus dataset size and build time. SQLite paired protocol: same key/value bytes, same key order and count, same read key sequence, same machine and build profile; load SQLite via prepared INSERTs in one transaction, then run identical point-read loop. 15 paired runs, alternating engine order, report median and spread. Warm = OS page cache warm; cold = cache dropped between runs where permitted. Limitations: single machine, no concurrency, no durability/fsync comparison, cache state not fully controlled, small bounded dataset; results are indicative only.

Run full offline Rust and Python suites. Record raw evidence and limits.
