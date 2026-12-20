# TASK-128 — M6 current LSM and SQLite paired baseline

## Goal

Measure the current Rust LSM against SQLite for supported bulk inserts on the same office machine. Compare with the published 2026-12-01 baseline using exact revisions and report regressions as well as improvements. This task measures current behavior and does not change engine guarantees.

## Scope

Use the existing `experiments/bench/lsm_compare.py` and the protocol in `docs/benchmarks/README.md`. Run from a clean checkout of a verified `main` SHA in the single heavy-test window. Use SQLite WAL/FULL and OpDB EveryBatch with batches of 1,000. Run 15 paired fresh-database repetitions for each supported 10,000 and 100,000 row scenario with 16-byte and 256-byte values. Use the same seed and machine for both contenders. Do not run on VPS2 or production.

Keep the raw JSON and a concise report in `docs/benchmarks/`. Record command, SHA, hardware, software versions, durability scope, medians, spread, file sizes where supported, and the independent reopen and data checks. Include the historical comparison with its different machine and revision. State explicitly that this script does not support one million rows or the other workload classes. Any needed harness change must retain identical inputs and data checks.

## Acceptance

Every reported cell has at least 15 paired samples for each contender, a verified reopened result for every sample, and raw data. Recompute summary statistics independently from JSON. The report identifies unsupported scenarios and any failed or incomplete run. Run the relevant safe validation tests and required PR checks. A slower OpDB result is a valid result.
