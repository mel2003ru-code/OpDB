# TASK-101 — M2 mixed batch write cost

## Goal
Measure the effect of alternating puts and deletes on batch write cost
after TASK-100, compared with contiguous runs of the same operations.

## Scope
Add experiments/task_101_mixed_batch.py and
tests/test_task_101_mixed_batch.py. Keep engine behavior, storage and public
contracts unchanged. Use only temporary local databases.

## Tests and measurement
Use deterministic equivalent workloads of 1000 operations, at least 30
batches per ordering and Lens mode. Check each resulting Source and Lens
against an independent model, including repeated keys and absent deletes.
Report raw samples, medians, variability and environment. Explain ordering
differences honestly. Run full Python and offline Rust suites.
