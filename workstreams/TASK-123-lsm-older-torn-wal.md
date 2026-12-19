# TASK-123 — M6 fail closed on a torn non-newest WAL

## Goal
Create multiple live WAL segments with public APIs. Tear a complete-header record in an older segment while a newer segment contains acknowledged writes. Db::open must reject corruption before deleting any recovery files. Preserve all bytes, restore the segment and verify ordered replay and independent BTreeMap reads. Distinguish a torn newest segment. No engine changes.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_123_lsm_older_torn_wal.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap oracle where applicable. Run full offline Rust and Python suites. Record actual results and report limitations honestly.
