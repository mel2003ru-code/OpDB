# Proposal: M7 query surface and stable disk format

- Date: 2026-12-22
- Status: **ACCEPTED 2026-12-22 — owner decision recorded in
  [ADR-007](adr/ADR-007-query-surface-and-disk-format.md).** The proposal text
  below is kept as the decision brief; the accepted decision is ADR-007.
- Related: [ROADMAP.md](../ROADMAP.md) M6/M7,
  [issue #53](https://github.com/mel2003ru-code/OpDB/issues/53) (owner decision on
  native engine), [issue #74](https://github.com/mel2003ru-code/OpDB/issues/74),
  [docs/adr/ADR-006-trust-boundary.md](adr/ADR-006-trust-boundary.md),
  [docs/LSM_DESIGN.md](LSM_DESIGN.md)

## Problem

Two decisions block every M6/M7 claim:

1. What is the public query surface? M7 in the roadmap is **owner decision:
   approach first**. The Lens stays the correctness reference; the Rust engine
   is not called working until its benchmark is published. SQL support is not
   implemented anywhere.
2. When is the native (Rust) disk format allowed to become stable, and on what
   evidence? The README states the implementation is experimental; ADR-006 is
   the trust boundary, not a format contract.

## Options for the query surface (M7)

| # | Option | Pros | Cons |
| --- | --- | --- | --- |
| A | SQLite-compatible SQL subset over the Rust engine | Familiar ops, reuses known tooling, incremental growth | Huge surface; SQL semantics (collations, transactions) drag in a lot of scope; hard to keep "standard library only" |
| B | Typed KV + filter + aggregates (get/put/delete/scan/aggregate) in a native Rust client | Honest fit with what exists (`lsm`, `btree`), bounded scope, easy to oracle-test | Loses the SQL familiarity; ecosystem tools awkward |
| C | SQL through a thin adapter over B (SQLite driver or embedded SQL parser) | Correct-by-comparison with SQLite as reference | Adds a new engine region and translation layer; adds dependency unless hand-written |

A reasonable owner choice is **B now, A as a later stage**: the engine is
research-grade; the cheapest honest surface is the one that matches the tested
core and leaves room. **The owner chose B (2026-12-22, ADR-007).**

## Options for the disk format

| # | Option | Pros | Cons |
| --- | --- | --- | --- |
| 1 | Keep format unstable ("research v0", no compat promise) | Matches current status quo; low burden | Each alpha churns formats; users cannot trust reopens |
| 2 | Freeze a small v1: LSM files (memtable/WAL/SSTable + manifest) with a versioned manifest and no migration promise | Bounded, testable, honest | Freezes early; must be marked experimental until benchmarks land |
| 3 | Freeze full v1 (LSM + B-tree + page cache) | One stable surface | Huge; probably nothing is ready |

Option 2 with a documented "no compatibility guarantee across alphas" banner
is the smallest honest boundary. **The owner chose versioned v1 for the LSM
only (2026-12-22, ADR-007); the persistent B-tree stays unstable.**

## Recommendation (not a decision)

- M7: Option B first, with a written contract that everything beyond the
  tested surface is `NOT_IMPLEMENTED`. Revisit A after the benchmark is
  published and a same-language comparison exists.
- Format: versioned v1 for LSM only (manifest with schema version, no
  compatibility promise across alphas), frozen before any production-like
  claim; B-tree stays unstable.

## Owner questions to answer (use the journal, not this file)

1. Query surface: A, B or C?
2. When and on what evidence does any on-disk format become stable?
3. What should the README say about M7 until the owner answers?

## Evidence not yet gathered

- No point/range read or transaction-latency benchmark exists for the Rust
  engine (only bulk insert and a point-read study, and SQLite-side numbers are
  Python-call-overhead-inclusive).
- No reader/writer split, no committed SQL conformance oracle, no disk image
  inspection tooling to anchor a stable format.
- No formal proof of recovery or crash-safety across engines.

Acceptance of this proposal does not itself freeze anything; it is a decision
brief for the owner.
