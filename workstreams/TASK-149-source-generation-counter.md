# TASK-149 — M3: Source generation counter and triggers for external writes

- Milestone: M3
- Split from: TASK-137 (see `TASK-137-m3-external-source-write-detection.md` and PR #345; this is part 1 of 3; replaces TASK-146 after attempt_limit)
- Depends on: current `main`
- Deliverable: **one pull request** against `main`

## Goal
Implement the foundation required by `docs/adr/ADR-008-external-source-write-detection.md`:
a durable generation counter for `opdb_source_kv` maintained by SQLite triggers.
Every INSERT, UPDATE or DELETE on Source — including a direct write through a separate
`sqlite3` connection while the store is closed — must advance the counter. This task
only adds the counter and triggers; stale-detection and Lens rebuild follow in
TASK-147 (NumericTruthStore) and TASK-148 (PersistentTruthStore). Public API,
query results and the existing Lens contents must not change.

## What to build
In `opdb/core.py` (TruthStore initialization/open), idempotently:

1. Create `opdb_source_gen(singleton INTEGER PRIMARY KEY CHECK(singleton=1), generation INTEGER NOT NULL)` and initialize its single row to `0` with `INSERT OR IGNORE`.
2. Install `AFTER INSERT`, `AFTER UPDATE` and `AFTER DELETE` triggers on `opdb_source_kv` that increment `opdb_source_gen.generation` for `singleton=1` (triggers update only the counter table and cannot recurse).
3. Install them on every open so files created before this change keep opening and receive the triggers without data loss.

Do not touch `opdb_source_kv` contents, existing Lens tables or public methods.

## Tests that must exist (new file `tests/test_task_149_source_generation_triggers.py` only)
- A store written through `TruthStore`/`NumericTruthStore` advances the counter on `put` and `delete`.
- A separate `sqlite3` connection executing INSERT, UPDATE and DELETE on `opdb_source_kv` while OpDB is closed advances the counter; this also works after opening a legacy file that lacked the counter table and triggers.
- Reopening the store is idempotent: existing generation is preserved, not reset, and no duplicate trigger rows exist.
- Ordinary reads and existing tests are unchanged; compare the expected counter value with a plain SQL/Python model, not with the implementation under test.

## Measurement
Record the trigger overhead (e.g. 1000 and 10000 SQLite inserts with and without the triggers on temporary files) and any open cost in the PR text with CPU, RAM, OS, disk type, Python, SQLite and exact SHA.

## Scope limits
`opdb/core.py` plus the new test file `tests/test_task_149_source_generation_triggers.py`; standard library only; about 150 lines or fewer including tests. No protected files; no lossy migration; no public API or Lens-format change.
