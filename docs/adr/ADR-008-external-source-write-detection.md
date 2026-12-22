# ADR-008: detection of an external Source write made while the store is closed

- Date: 2026-12-22
- Status: **ACCEPTED** by the project owner (decision confirmed in the
  owner-question session of 2026-12-22)
- Amends: [ADR-006](ADR-006-trust-boundary.md) item 2 (out-of-scope external
  writes) for **detection only**, not for authentication
- Implements: TASK-137 (`workstreams/TASK-137-m3-external-source-write-detection.md`)

## Problem

ADR-006 puts a writer that bypasses the OpDB API outside the threat model.
PROGRESS.md (2026-11-26) recorded the practical consequence: a write directly
into `opdb_source_kv` while the file is closed is not noticed at open
(`open_mode` stays `PERSISTED`), and `numeric_stats` then answers from the
stale Lens (Source 65 over 6 rows versus Lens 15 over 5). ROADMAP.md M3
marked widening that scope as an owner decision.

## Decision

**Detection is now in scope; authentication is not.**

1. An outside change to `opdb_source_kv` made while the store is closed must
   be detected at the next open (and, where cheap, on the existing `_refresh`
   path), and the Lens must be dropped and rebuilt from Source, answering
   exactly like Source (fail closed if the rebuild fails).
2. A privileged writer that also rewrites the Lens tables, the generation
   marker and the Source together remains **out of scope** — this is
   consistency detection, not security against an active attacker with the
   same file permissions (ADR-006's single-writer assumption stays).
3. Implementation approach (owner may adjust during TASK-137): a generation
   counter on `opdb_source_kv` maintained by SQLite triggers (`AFTER INSERT`,
   `AFTER UPDATE`, `AFTER DELETE`) and compared with the value recorded when
   the Lens was built.

## Consequences

- TASK-137 is `READY` in `workstreams/BACKLOG.md`.
- No change to the public API or to the existing typed KV contract.
- Store files created before the change must still open (rebuild or fallback
  is acceptable).
- README/ROADMAP wording (trust boundary note) stays an owner edit.
