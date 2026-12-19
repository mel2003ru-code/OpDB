# TASK-127 — M6 preserve recovery files on invalid LSM manifest

## Goal
Corrupt a complete manifest after creating flushed tables and live WAL writes. Include orphan temporary files and unlisted SST files. Verify Db::open fails without changing any recovery files, restore the manifest and verify sorted orphan reporting and independent BTreeMap reads across reopen. No engine changes.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_127_lsm_manifest_fail_closed.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap oracle where applicable. Run full offline Rust and Python suites. Record actual results and report limitations honestly.
