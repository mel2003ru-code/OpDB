# TASK-107 — LSM flush crash boundaries

## Goal
Verify acknowledged mixed writes survive every public flush crash injection boundary with multiple generations of tables and a live WAL.

## Scope
Add only rust/opdb-core/tests/task_107_flush_boundaries.rs. Use public Db and CrashPoint APIs, Rust std and temporary directories. Preserve engine, storage format and public contracts.

## Acceptance
For AfterSstWritten, AfterManifestWritten and AfterOldFilesDeleted, use an independent BTreeMap of mixed overwrites and deletes across flushed and unflushed generations. Inject the failure on flush, verify the error and refusal of subsequent writes, drop the handle and reopen twice. Check all keys and scans against the map and verify new acknowledged writes survive another reopen. This is process-level fault injection, not a power-loss guarantee. Run full offline Rust and Python suites.
