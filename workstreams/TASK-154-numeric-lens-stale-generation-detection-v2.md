# TASK-154 — M3: NumericTruthStore detects stale Source generation and rebuilds the Lens (retry)

- Milestone: M3
- Split from: TASK-137 (see `TASK-137-m3-external-source-write-detection.md` and PR #345; part 2 of 3)
- Replaces: TASK-147 after its bounded attempt limit; acceptance is identical
- Depends on: TASK-153 (Source generation table and triggers; the replacement for TASK-149)
- Deliverable: **one pull request** against `main`

## Goal
Use the Source generation from TASK-153 in `NumericTruthStore` so an outside write to
`opdb_source_kv` while the store is closed is detected at the next open, and the Lens
is rebuilt from Source. This is detection only, per ADR-008: no authentication and no
protection against a writer that also rewrites the Lens. Existing stores must keep
opening without data loss. Migrate the metadata schema explicitly instead of inserting
six values into a five-column `opdb_nlens_meta` table.

## What to build
In `opdb/numeric.py`:

1. Add `lens_gen INTEGER` to `opdb_nlens_meta`: include it in new tables and, for existing files, inspect `PRAGMA table_info(opdb_nlens_meta)` and add the missing column with a safe `ALTER TABLE` (no data loss; never insert six values into five columns).
2. When `rebuild()` writes metadata, store the current `opdb_source_gen.generation` in `lens_gen` in the same transaction. In `apply()`, after Source rows are written and triggers advance the counter, save the new current generation in the existing metadata update (leave the overflow path untrusted as today).
3. In `_validate()`, read `lens_gen` together with the existing metadata. Treat missing/NULL or any value differing from the current Source generation as `"stale generation"` (the existing reason string), preserving all existing checks and exact reasons (`missing metadata`, `incompatible schema version`, `grouping function changed`, `malformed metadata`, `corrupt Lens row`, `Lens rows disagree with stored totals`).
4. Mismatch follows the existing `_rebuild_or_fallback()` path: a healthy reopen stays `PERSISTED` with empty `open_reason`; a stale reopen yields `open_mode == "REBUILT"` and `open_reason == "stale generation"` when rebuild succeeds; failure remains fail-closed from Source. A file created before this change opens once (rebuild or fallback is acceptable), then records `lens_gen`.

## Tests that must exist (new file `tests/test_task_154_numeric_stale_generation.py` only)
- Acceptance repro: build a numeric store, close it, write to `opdb_source_kv` through a separate `sqlite3` connection (update one value and insert one row), reopen → `open_mode == "REBUILT"`, `open_reason` contains `stale generation`, and `numeric_stats(g)` equals a plain Python dict model of Source (acceptance example: 6 rows, sum 65, not stale 5/15).
- Separate INSERT-only, UPDATE-only and DELETE-only outside writes while closed are each detected the same way.
- Reopening a healthy untouched store stays `PERSISTED` with `open_reason == ""` and answers from the Lens (independent model comparison).
- Existing TASK-027 damaged-metadata and TASK-032 rebuild/reopen tests pass unchanged; a pre-change file without `lens_gen` opens and rebuilds/falls back safely; failed rebuild during open stays fail-closed.
- Use only the new test file, standard library, independent plain Python/SQL model.

## Implementation and test environment notes
- `NumericTruthStore` is defined in `opdb/numeric.py`. `TruthStore` is defined in `opdb/core.py`: import each class from its own module; never import `NumericTruthStore` from `opdb.core`.
- pytest is NOT installed in the isolated sandbox. Use only the Python standard library, including `unittest` and `unittest.TestCase`; do not import pytest or use pytest fixtures.
- Legacy metadata/test helpers must tolerate pre-change tables without `lens_gen`/`opdb_source_gen` before migration (catch `sqlite3.OperationalError` or inspect `sqlite_master` where appropriate) instead of aborting with `no such table`.
- Preserve every existing validation reason and check order; keep the change minimal.

## Measurement
Record the extra open cost (one additional metadata/source-generation row read) and any write overhead; report exact machine/toolchain/SHA and raw numbers in the PR text.

## Scope limits
`opdb/numeric.py` plus the new test file `tests/test_task_154_numeric_stale_generation.py`; standard library only; about 150 lines or fewer including tests. No protected files; no public API or existing Lens query result changes; do not weaken existing tests.
