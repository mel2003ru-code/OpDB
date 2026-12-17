# OpDB roadmap

Set by the project owner. Agents plan tasks from the first unfinished
milestone and do not reorder or rewrite this file.

**Aim.** An open embedded database whose derived structures ("Lenses")
answer common questions far faster than recomputation and are checked
against the authoritative data, so a fast answer is never a wrong one.

## Development priorities

Follow the owner's [development and research strategy](STRATEGY.md).
Across cycles, aim for 70% engine development, 20% research and 10%
comparative testing. Keep one task queue. Preserve work already in progress.

- **Baseline and correctness (M2–M5).** Recheck Lens write overhead against
  M1 on matching workloads. Report absolute times for both modes. Keep
  Python/SQLite as an independent reference where applicable. Apply
  [ADR-001](docs/adr/ADR-001.md) and [ADR-006](docs/adr/ADR-006-trust-boundary.md).
- **Native engine (M6).** Rust Core is the main engineering priority.
  Profile LSM and paged B-tree costs before changing them. Check durability,
  corruption handling, recovery and the supported concurrency model.
- **Research (M1–M6).** Test hypotheses against a control and an independent
  oracle. Distinguish model results from native engine measurements.
  Include maintenance, validation and resource costs before integration.
- **Comparisons (M5–M6).** Start with SQLite. Add PostgreSQL and MySQL
  (InnoDB) only for comparable supported operations. Follow the
  [benchmark protocol](docs/benchmarks/README.md) and strategy sections
  9–13. Use at least 15 paired runs per official scenario, matching batch
  sizes and durability, and retain raw data and exact revisions.
- **Product direction (M7).** The performance targets in strategy section 17 remain goals.
  The owner decides the SQL approach, stable disk format and public release.

## Milestones

| # | Milestone | Done when | Status |
| --- | --- | --- | --- |
| M1 | Lens 0.1: one engine-maintained aggregate | Lens equals Source in all tests; read speed-up measured | Done (TASK-006) |
| M2 | Cheaper writes with a Lens | 1,000-row batch overhead cut by at least a third; small defects from M1 fixed | In progress. TASK-034 merged in #139. Local measurements in [#284](https://github.com/mel2003ru-code/OpDB/pull/284) met the numerical target on one workload. Recheck both modes after Source changes. |
| M3 | Lens survives restart | Lens state stored in the same transaction as data; opening a 1M-row database does not rescan it; a damaged or stale stored Lens is detected and rebuilt | Persistent Lens prototype. Direct external writes while closed can go undetected. ADR-006 covers writes through OpDB only. Widening that scope requires an owner decision. |
| M4 | More than one Lens | Aggregates over numeric values (sum, min, max) and caller-defined grouping, each with an oracle test | Experimental numeric Lens and grouping (TASK-014, TASK-029). See [limits](docs/M4_NUMERIC_LENS.md). |
| M5 | Honest comparison harness | The same aggregate workload run against plain SQLite (index, triggers) and OpDB on one machine, scripts and raw numbers in the repository | Done (TASK-015); a wider harness against SQLite and the Rust engine is TASK-035..039 (`docs/benchmarks/README.md`) |
| M6 | Native storage experiments (Rust) | Language approved by the owner (issue #74, 2026-11-19); experimental storage v0 in `rust/opdb-core` (TASK-018..021). Owner decision of 2026-11-26: stage 1 is an LSM engine in Rust aimed at bulk inserts (`docs/LSM_DESIGN.md`, TASK-040); stage 2 is a paged B-tree aimed at reads, started only after stage 1 is benchmarked against SQLite (TASK-041). The Lens stays the working correctness reference. The Rust engine is not called working until its benchmark is published | In progress. [LSM bulk results](docs/benchmarks/LSM_VPS1_2026-12-01.md) and [persistent B-tree cache measurements](docs/benchmarks/TASK-091.md) cover specific workloads. TASK-096 pins published roots. |
| M7 | Query surface (SQL or a subset) | **Owner decision** on approach first | Owner decision |
