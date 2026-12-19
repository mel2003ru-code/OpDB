# TASK-116 — M6 sustained LSM mixed workload and recovery

## Goal
Exercise a deterministic sustained mixed workload across at least 40 generations with binary keys, repeated overwrites, deletes and resurrection. Periodically flush, compact, close and reopen using the public Db API. Compare point reads and ordered prefix scans against an independent BTreeMap after each phase. Check continued writes after reopen and bound runtime and data size. Report actual operations and reopen counts. No engine changes.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_116_lsm_sustained_mixed_workload.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap oracle where applicable. Run full offline Rust and Python suites. Record actual results and report limitations honestly.
