# TASK-137 — M3: an external write to Source while the file is closed is detected at open and the Lens is rebuilt

## Status

`BLOCKED_OWNER` — needs an owner decision on the trust boundary first.
ADR-006 puts a writer that bypasses the OpDB API outside the threat model;
ROADMAP.md M3 says "widening that scope requires an owner decision". If the
owner agrees to widen detection (not authentication), this task becomes
`READY`; otherwise it stays closed.

## Problem

Recorded in PROGRESS.md (2026-11-26):

> a write to `opdb_source_kv` behind OpDB's back while the file is closed is
> NOT noticed at open (`open_mode` stays `PERSISTED`) and `numeric_stats`
> then answers from the stale Lens, e.g. Source sum 65 over 6 rows against
> Lens sum 15 over 5 rows.

Cause: `opdb_meta.commit_seq` advances only in the OpDB write path, and
`opdb_nlens_meta.lens_seq` is compared with it on open. An outside write to
`opdb_source_kv` leaves both unchanged, so `NumericTruthStore._validate()`
returns `None`, `open_mode` stays `"PERSISTED"`, and `numeric_stats` answers
from the Lens.

## Goal

Detect an outside change to `opdb_source_kv` made while the store was closed
and fall back to rebuilding the Lens from Source, exactly as for a damaged
stored Lens. This is detection, not authentication: a privileged writer that
also rewrites the Lens tables stays out of scope (ADR-006).

## What to build

One engine change, not a test-only task. Suggested mechanism (owner may pick
another): a generation counter on Source maintained by SQLite triggers on
`opdb_source_kv` (`AFTER INSERT`, `AFTER UPDATE`, `AFTER DELETE`), stored in
a small `opdb_source_gen` row; `NumericTruthStore` records the value at rebuild
time in `opdb_nlens_meta` (or compares it with the value captured when the
Lens was built) and treats a mismatch at open as `"stale generation"`, which
already triggers `_rebuild_or_fallback()`.

Constraints:

- No change to the public API, the typed KV contract, or the existing Lens
  query results.
- No schema change that loses data on an existing store file; a store created
  before the change must still open (rebuild or fallback is fine).
- Triggers capture writes from any connection, including `sqlite3` ones, while
  OpDB writes stay single-writer (ADR-006 unchanged).
- Keep the existing fail-closed path intact: if the rebuild fails, reads must
  still answer from Source.

## Acceptance

1. Repro from PROGRESS.md: build a store, close it, write to
   `opdb_source_kv` through a separate `sqlite3` connection (update one value
   and insert one row), reopen → `open_mode == "REBUILT"`, `open_reason`
   names the stale generation, and `numeric_stats(g)` equals a plain Python
   dict model (Source 65 over 6 rows, not the stale 15 over 5).
2. Any of INSERT / UPDATE / DELETE directly on `opdb_source_kv` while closed
   is detected the same way.
3. Reopening a healthy, untouched store still gives `open_mode ==
   "PERSISTED"` and answers from the Lens.
4. Existing tests for TASK-027 (metadata damage) and TASK-032 (rebuild and
   reopen) still pass; a damaged metadata test keeps its exact `open_reason`
   values.
5. `tests/` additions only as new files, standard library only.

## Scope

`opdb/numeric.py`, optionally `opdb/persistent.py` if the same detection is
wanted there, plus one new test file under `tests/`. One task PR, about 150
lines or fewer including tests.

## Notes checked against the engine

- A group is the part of a key before the first `/`; `numeric_stats(g)` takes
  the group name.
- Values are 8-byte big-endian signed integers: `x.to_bytes(8, "big", signed=True)`.
- `NumericTruthStore._validate()` currently checks only `opdb_nlens_meta`,
  `opdb_nlens_group` and `opdb_meta`; `opdb_nlens_val` is checked lazily by
  `_extreme()`.
- Do not weaken `source_digest` or any existing test.

## Measurement

Record the extra open cost (trigger overhead on writes, one extra row read at
open) in the task PR.
