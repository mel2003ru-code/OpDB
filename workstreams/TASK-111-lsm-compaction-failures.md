# TASK-111 — M6 compaction crash boundaries with live WAL

## Goal
Test compact after multiple flushed generations and acknowledged unflushed mixed writes. Exercise supported CrashPoint values where compact invokes them, reopen twice and compare reads and scans against BTreeMap. Check subsequent writes and tombstones. Process errors do not establish power-loss guarantees. No engine changes.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_111_lsm_compaction_failures.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap oracle where applicable. Run full offline Rust and Python suites. Record actual results and report limitations honestly.
