# TASK-147 — M3: NumericTruthStore detects stale Source generation and rebuilds the Lens

- Milestone: M3
- Split from: TASK-137 (see `TASK-137-m3-external-source-write-detection.md` and PR #345; this is part 2 of 3)
- Depends on: TASK-149 (Source generation table and triggers)
- Deliverable: **one pull request** against `main`

## Goal
Use the Source generation from TASK-149 in `NumericTruthStore` so an outside write to
`opdb_source_kv` while the store is closed is detected at the next open, and the Lens
is rebuilt from Source. This is detection only, per ADR-008: no authentication and no
protection against a writer that also rewrites the Lens. Existing stores must keep
opening without data loss. The earlier combined attempt (PR #345) failed because it
supplied six values to the five-column `opdb_nlens_meta`; migrate the metadata schema
explicitly instead.

## What to build
In `opdb/numeric.py`:

1. Add `lens_gen INTEGER` to `opdb_nlens_meta`: include it in new tables and, for existing files, inspect `PRAGMA table_info(opdb_nlens_meta)` and add the missing column with a safe `ALTER TABLE` (no data loss; never insert six values into five columns).
2. When `rebuild()` writes metadata, store the current `opdb_source_gen.generation` in `lens_gen` in the same transaction. In `apply()`, after Source rows are written and triggers advance the counter, save the new current generation in the existing metadata update (leave the overflow path untrusted as today).
3. In `_validate()`, read `lens_gen` together with the existing metadata. Treat missing/NULL or any value differing from the current Source generation as `"stale generation"` (the existing reason string), preserving all existing checks and exact reasons (`missing metadata`, `incompatible schema version`, `grouping function changed`, `malformed metadata`, `corrupt Lens row`, `Lens rows disagree with stored totals`).
4. Mismatch follows the existing `_rebuild_or_fallback()` path: a healthy reopen stays `PERSISTED` with empty `open_reason`; a stale reopen yields `open_mode == "REBUILT"` and `open_reason == "stale generation"` when rebuild succeeds; failure remains fail-closed from Source. A file created before this change opens once (rebuild or fallback is acceptable), then records `lens_gen`.

## Tests that must exist (new file under `tests/` only)
- PROGRESS repro: build a numeric store, close it, write to `opdb_source_kv` through a separate `sqlite3` connection (update one value and insert one row), reopen → `open_mode == "REBUILT"`, `open_reason` contains `stale generation`, and `numeric_stats(g)` equals a plain Python dict model of Source (acceptance example: 6 rows, sum 65, not stale 5/15).
- Separate INSERT-only, UPDATE-only and DELETE-only outside writes while closed are each detected the same way.
- Reopening a healthy untouched store stays `PERSISTED` with `open_reason == ""` and answers from the Lens (independent model comparison).
- Existing TASK-027 damaged-metadata and TASK-032 rebuild/reopen tests pass unchanged; a pre-change file without `lens_gen` opens and rebuilds/falls back safely; failed rebuild during open stays fail-closed.
- Use only new test files, standard library, independent plain Python/SQL model.

## Measurement
Record the extra open cost (one additional metadata/source-generation row read) and any write overhead; report exact machine/toolchain/SHA and raw numbers in the PR text.

## Scope limits
`opdb/numeric.py` plus one new test file under `tests/`; standard library only; about 150 lines or fewer including tests. No protected files; no public API or existing Lens query result changes; do not weaken existing tests.
