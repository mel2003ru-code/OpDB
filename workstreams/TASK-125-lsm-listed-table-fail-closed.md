# TASK-125 — M6 preserve recovery files when a listed SST is invalid

## Goal
Test opening an LSM with a missing or invalid-header manifest-listed SST. Create orphan temporary and unlisted table files plus a live WAL. Verify open fails without deleting or modifying recovery files. Restore the listed table and reopen, check orphan reporting and independent BTreeMap reads. No engine changes.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_125_lsm_listed_table_fail_closed.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap oracle where applicable. Run full offline Rust and Python suites. Record actual results and report limitations honestly.
