# TASK-114 — M6 compaction across overlapping table generations

## Goal
Test compaction with many overlapping SSTables, tombstone-only ranges and keys resurrected after deletion. Compare point reads, prefix scans and reopen with BTreeMap after each generation. Check obsolete tables are removed without resurrecting deleted keys. No engine changes.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_114_lsm_compaction_overlap.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap oracle where applicable. Run full offline Rust and Python suites. Record actual results and report limitations honestly.
