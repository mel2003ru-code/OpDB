# TASK-148 — M3: PersistentTruthStore detects stale Source generation and rebuilds the Lens

- Milestone: M3
- Split from: TASK-137 (see `TASK-137-m3-external-source-write-detection.md` and PR #345; this is part 3 of 3)
- Depends on: TASK-153 (Source generation table and triggers; replacement for TASK-149)
- Deliverable: **one pull request** against `main`

## Goal
Give `PersistentTruthStore` the same stale-generation detection required by ADR-008:
an external change to `opdb_source_kv` while the store is closed must be detected at
the next open and the persisted Lens rebuilt from Source. This task covers only
`opdb/persistent.py`; NumericTruthStore is TASK-154. Detection is not authentication
(a writer that also rewrites Lens tables stays out of scope), and existing files must
keep opening without data loss.

## What to build
In `opdb/persistent.py`:

1. Add `lens_gen INTEGER` to `opdb_lens_meta`: include it in the new-table schema and safely migrate existing five-column tables using `PRAGMA table_info(opdb_lens_meta)` plus `ALTER TABLE ADD COLUMN` (no data loss; never supply six values to a five-column table).
2. In `rebuild()`, record the current `opdb_source_gen.generation` in `lens_gen` in the same transaction. In `apply()`, after Source writes (and trigger-driven generation increment), update `lens_gen` together with the existing Lens metadata update when the Lens remains trusted.
3. In `_validate()`, read `lens_gen` and compare it with the current Source generation from `opdb_source_gen`; missing/NULL or mismatch returns `"stale generation"` (same reason string as the existing sequence mismatch), preserving every existing validation message and order of checks.
4. On mismatch use the existing `_rebuild_or_fallback()` path: healthy untouched store stays `PERSISTED` with empty `open_reason`; stale store rebuilds (`open_mode == "REBUILT"`, `open_reason == "stale generation"`); failure remains fail-closed via `group_stats`/Source. Legacy files without `lens_gen` open once via migration (rebuild or fallback acceptable) and then store the generation.

## Tests that must exist (new file under `tests/` only)
- Close a fresh persistent store, modify `opdb_source_kv` through a separate `sqlite3` connection (update, insert, delete cases), reopen → `open_mode == "REBUILT"`, `open_reason` contains `stale generation`, and `group_stats(g)` equals a plain Python Source model (count/sum/bytes), not stale Lens totals.
- Healthy untouched reopen stays `PERSISTED` with empty `open_reason` and serves the Lens.
- Existing TASK-012/TASK-013/TASK-027/TASK-032 style tests pass unchanged; a pre-change file without `lens_gen` opens and rebuilds/falls back safely; rebuild failure remains fail-closed.
- New test file only, standard library, independent model/reference. pytest is NOT installed in the sandbox: use `unittest` from the standard library, not pytest or pytest fixtures.

## Measurement
Record extra open cost (one generation read) and write overhead; include exact machine, toolchain and SHA with raw numbers in the PR text.

## Scope limits
`opdb/persistent.py` plus one new test file under `tests/`; standard library only; about 150 lines or fewer including tests. No protected files; no public API or Lens result changes; do not weaken existing tests.
