# TASK-106 — LSM reads after ownership release

## Goal
Prevent a closed LSM handle from returning stale data after another owner opens the directory. Preserve reads from a poisoned writer that still owns the directory, as required by existing tests.

## Scope
Change only rust/opdb-core/src/lsm/db.rs and add rust/opdb-core/tests/task_106_closed_reads.rs. Keep public signatures, storage format, and the infallible memtable-only scan unchanged. The ownership lock is released by close. Return Error::Closed from fallible reads after release.

## Acceptance
Use an independent BTreeMap. Keep the old handle after close, open a new owner, overwrite and delete keys, flush and compact. Check try_get, scan_all and scan_limit on the old handle including zero limit, and verify the new owner and reopen against the map. Run full offline Rust and Python suites. Preserve existing poisoned-writer behavior.
