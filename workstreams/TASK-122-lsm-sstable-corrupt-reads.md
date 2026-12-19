# TASK-122 — M6 indexed SSTable reads under block corruption

## Goal
Test public SsTable reads with corruption in a known data block of a multi-block table. Verify unaffected point lookups where supported, explicit corruption errors for the damaged block and full iteration, and unchanged on-disk bytes after failed reads. Use valid independent BTreeMap data and temporary files. Respect documented eager versus lazy validation; report actual behavior. No engine changes.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_122_lsm_sstable_corrupt_reads.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap oracle where applicable. Run full offline Rust and Python suites. Record actual results and report limitations honestly.
