# TASK-102 — M2 batch commit amortization

## Goal
Measure how transaction size affects the cost of applying the same 1000
operations after TASK-101. Identify the contribution of repeated commits to
Lens write overhead without changing durability guarantees.

## Scope
Add experiments/task_102_batch_amortization.py and
tests/test_task_102_batch_amortization.py. Use public TruthStore methods and
temporary databases. Keep engine behavior, storage and public contracts unchanged.

## Tests and measurement
For each round apply the same seeded operations in chunks of 100, 500 or
1000, with Lens on and off. Run at least 30 rounds per scenario. Check Source
and Lens against an independent dict after each round, including deletes and
repeated keys. Report raw timings, medians, variability and environment.
Explain measured differences without assuming a speedup. Run full Python
and offline Rust suites.
