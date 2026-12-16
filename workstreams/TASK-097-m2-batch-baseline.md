# TASK-097 — M2 comparable batch-write baseline

## Goal
Measure whether current Lens batch write overhead improved against the M1
baseline on the same machine and workload. The M1 baseline is merge
`e599dd4d3f303756a3d83523fc65aacd2e67d31f` (PR #41). A negative or
inconclusive result is acceptable.

## Build
Add a standalone reproducible benchmark in `experiments/` and a new test
under `tests/`. Run the same seeded 1,000-operation batches against M1 and
current `TruthStore.apply`, with Lens enabled and disabled, on fresh local
files containing identical initial rows. Use inserts, overwrites, deletes,
and repeated keys. Keep setup, rebuild and cleanup outside timed intervals.
Accept an explicit local checkout of the baseline; never fetch or run remote
code automatically. Record both SHAs, machine, Python and SQLite versions,
raw timings and median and variability for at least 30 batches per scenario.
Check Source rows and Lens aggregates against a separate Python model.
Report comparable overhead and change with the workload and limitations.
Do not claim the one-third target unless the measurements support it.

## Acceptance
Test deterministic workload generation, oracle equality, and timing summary
with small temporary files. Run the full Python suite. Include actual measured
results and commands in the PR, or state clearly why a baseline could not be
run. Do not change engine behavior, existing tests, stored formats or deployment.
Only new experiment and test files plus the backlog status are in scope.
