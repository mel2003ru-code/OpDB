# TASK-100 — M2 group cardinality batch costs

## Goal
Measure Lens batch maintenance across low and high group cardinality and
identify the cost of updating many distinct groups after TASK-099.

## Scope
Add experiments/task_100_group_cardinality.py and
tests/test_task_100_group_cardinality.py. Keep engine behavior unchanged.
Use the public TruthStore API and temporary local databases. No schema or
public contract changes.

## Tests and measurement
Use seeded workloads with 1, 10 and 1000 groups, 30 batches of 1000
operations each, with Lens on and off. Compare Source and group aggregates
to an independent dict, including mixed deletes and repeated keys. Record
raw timings, median, variability and environment. Clearly distinguish
measured costs from hypotheses. Run full Python and offline Rust suites.
