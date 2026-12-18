# TASK-105 — Pinned roots across publication failures

## Goal
Measure correctness coverage of pinned B-tree snapshots across each existing
publication failure boundary after TASK-104. Verify reopen observes the manifest
that was actually renamed and existing snapshots remain readable.

## Scope
Add only rust/opdb-core/tests/task_105_pinned_failure_boundaries.rs. Preserve
engine code, public APIs, storage formats and existing tests. Use Rust std,
temporary directories and public RootPublisher, PinnedRoot and DiskPage APIs.

## Tests and measurement
For each CommitBoundary, create an independent database, publish a baseline,
pin and clone its root, then inject an I/O failure during the next publication.
Check fail-closed writer behavior, the pinned baseline and rejection of future
pages. After dropping the writer, ensure the clone holds ownership until dropped.
Reopen and compare the recovered root and its pages with an independent BTreeMap:
before Renamed the old manifest remains, after Renamed the new one is visible
in this process-level fault test. Do not claim power-loss durability from it.
Run full offline Rust and Python suites and record the boundary cases checked.
