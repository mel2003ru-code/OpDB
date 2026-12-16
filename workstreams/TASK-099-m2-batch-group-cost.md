# TASK-099 — M2 repeated-key Lens group work

## Goal
Measure and reduce repeated group derivation during Lens batch maintenance
where keys recur, after TASK-098. Preserve operation order and atomicity.

## Scope
Change opdb/core.py and add tests/test_task_099_group_cost.py and
experiments/task_099_group_cost.py. Any reuse of derived groups must be
limited to one batch and preserve behavior for unusual string subclasses.
Keep SQLite writes, validation, version checks, failure handling and the
public API unchanged. No storage format changes.

## Tests and measurement
Use an independent dict and direct Source queries to check Lens after each
batch. Include mixed puts/deletes, repeated keys, Unicode, missing keys,
rollback and a second connection. Compare at least 30 batches of 1000
operations for repeated and distinct keys against the unchanged base on the
same machine. Report raw timings, median and variability. Retain only a
measured repeatable gain, otherwise report the negative result.
Run full Python and offline Rust suites.
