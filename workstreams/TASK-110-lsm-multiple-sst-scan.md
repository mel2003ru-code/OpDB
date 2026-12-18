# TASK-110 — M6 limited scans across overlapping SSTables

## Goal
Test scan_limit over at least three SSTables with overwrites and tombstones spanning block boundaries. Include binary prefixes, limits 0, 1, exact boundary and above result count. Compare ordered results against an independent BTreeMap before and after reopen. Preserve lazy error behavior for a later corrupt block when supported by the documented format. No engine changes.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_110_lsm_multiple_sst_scan.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap oracle where applicable. Run full offline Rust and Python suites. Record actual results and report limitations honestly.
