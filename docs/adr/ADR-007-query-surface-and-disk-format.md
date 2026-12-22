# ADR-007: query surface (M7) and stable disk format — owner decision of 2026-12-22

- Date: 2026-12-22
- Status: **ACCEPTED** by the project owner (answers recorded in issues
  [#339](https://github.com/mel2003ru-code/OpDB/issues/339); brief in
  `docs/SQL_SURFACE_AND_FORMAT_PROPOSAL.md`)
- Amends: ROADMAP.md M6/M7 status (owner to update the table), issue #53
  (native engine decision; language and final format were open there)
- Not a format implementation: this decision fixes the direction and the
  stability rule, not bytes or code.

## Decision

1. **M7 query surface — option B (typed KV + filter + aggregates).**
   The first public query surface of the native Rust engine is a typed
   key-value API with range filters and aggregates, matching the tested core
   (LSM, experimental B-tree). Anything not implemented in that surface is
   reported as `NOT_IMPLEMENTED`. SQL-compatible surface (option A) is
   deferred until after the native benchmark is published and a same-language
   comparison exists. Thin SQL adapter (option C) is not chosen now.
   The Python/SQLite Verified Lens remains the correctness reference.
2. **Stable disk format — versioned v1 for the LSM only.**
   The LSM files (WAL/memtable/SSTable + manifest with schema version) get a
   documented v1 boundary with an explicit "no compatibility guarantee across
   alphas" banner until the owner lifts it. The persistent B-tree stays
   unstable research v0. Freezing v1 must be backed by reproducible evidence
   (crash/corruption/recovery tests and published benchmark) and must not
   claim production readiness or power-loss proof.

## Consequences

- M7 tasks should target the typed KV API; no SQL parser or SQLite-compatible
  surface is planned at this stage.
- Any B-tree format work remains experimental; no compatibility promise.
- README / ROADMAP wording change is an owner edit (protected files).

## What this ADR does not decide

- No schema for the typed KV API is fixed here; tasks and contracts follow.
- No power-loss qualification, no production deployment, no stable release
  channel.
