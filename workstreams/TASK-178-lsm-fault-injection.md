# TASK-178 — M6 LSM fault-injection at WAL and MANIFEST boundaries

## Goal
Add fault-injection coverage for points where an LSM flush, publication or crash can leave a torn record: partially written WAL record, torn sync/commit, partial SSTable write and post-MANIFEST failure. The system must either recover to a complete pre-failure state or expose an explicit error; it must never silently invent data.

## Scope
Existing sources allowed: rust/opdb-core/src/lsm/wal.rs, rust/opdb-core/src/lsm/manifest.rs, rust/opdb-core/src/lsm/sstable.rs, rust/opdb-core/src/lsm/db.rs. Add the controlled failure-injection hooks needed to trigger the listed boundaries in tests; use temporary directories. Do not change storage format or public storage contracts. Do not modify protected files.

## Acceptance
Each injected failure at the listed boundaries produces either a complete pre-failure readable state that matches an independent BTreeMap oracle, or an explicit error with recovery files preserved; `repair_wal` may only discard a provably torn tail and never damages a valid prefix. Failures must be deterministic in tests and record byte boundaries.

## Measurement
Run the focused boundary-failure matrix across staged WAL/manifest/SSTable writes; verify oracle equality and verify repair behavior; run full offline Rust suite and record raw evidence and limits.
