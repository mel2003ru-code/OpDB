# TASK-120 — M6 preserve recovery files on corrupt live WAL

## Goal
Test that opening an LSM with a corrupt complete live WAL fails before deleting orphan temporary files or unlisted SST files. Use isolated temporary directories and public Db and WAL APIs. Verify file contents remain unchanged on failure, restore the valid WAL, reopen and check sorted recovered_orphans and independent BTreeMap reads. Distinguish incomplete headers from complete corruption. No engine changes.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_120_lsm_fail_closed_orphans.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap oracle where applicable. Run full offline Rust and Python suites. Record actual results and report limitations honestly.
