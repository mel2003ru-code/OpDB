# TASK-132 — M6 LSM memtable prefix range scans

## Goal
Avoid walking unrelated memtable keys in Db::scan and the memtable part of Db::scan_limit. Add a crate-private ordered prefix iterator on Memtable using BTreeMap::range with an inclusive lower bound and stop at the first key outside the prefix. Use it in the two existing scan paths. Preserve public signatures, tombstone handling, byte ordering and the existing disk read and corruption behavior of scan_all. No format or durability changes.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/db.rs, rust/opdb-core/src/lsm/memtable.rs. Add only rust/opdb-core/tests/task_132_lsm_memtable_prefix_range.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Compare Db::scan and scan_limit with independent BTreeMap oracles across binary, empty, absent and 0xff prefixes, tombstones, overwrites, limits zero and nonzero, and keys before and after the prefix. Verify scan remains memtable-only and scan_limit merges persisted tables correctly after flush and reopen. Include closed-handle behavior. Exercise a large memtable with sparse matches near its end. Check results against an independent BTreeMap after each phase. Do not change existing tests or public APIs.

## Measurement
Record at least 30 paired scans on identical large memtables using the former full iterator filter as control and the native scan as candidate. Report raw elapsed times, median and spread, key count and verified results. Include empty and near-end prefixes. Avoid a timing pass threshold. Run full offline Rust and Python suites.

Run full offline Rust and Python suites. Record raw evidence and limits.
