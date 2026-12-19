# TASK-118 — M6 ordered recovery of live WAL segments

## Goal
Test recovery of multiple complete live WAL segments in sequence using public WalWriter and Db APIs. Include overwrites and tombstones across segments, an incomplete final record repaired through Db::repair, and writes after repair. Compare point reads and ordered scans against an independent BTreeMap. Verify exact recovered state after two reopens. Use temporary directories. No engine changes.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_118_lsm_live_wal_order.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap oracle where applicable. Run full offline Rust and Python suites. Record actual results and report limitations honestly.
