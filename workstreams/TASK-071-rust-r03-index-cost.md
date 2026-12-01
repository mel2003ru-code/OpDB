# TASK-071 — Rust R03 primary-index cost probe

Goal: extend the existing Rust research cycle with a bounded, reproducible comparison of the in-memory B-tree's point/range/update operations against a linear vector scan, contributing partial evidence to R03.

Workload: seed `key_groups * 16` fixed-width keys into a degree-4 B-tree, apply `max(ops / 4, 1)` deterministic replacements, then run `ops` point lookups and inclusive range reads with deterministic hit/miss and range-width mixes. Record build time and p50/p95/p99 for indexed and scan point reads, range reads and replacements. Check the B-tree and scan state against an independent `BTreeMap` after every replacement and compare both read paths to the oracle outside timed intervals. A deliberate oracle-fault control must fail.

Required checks: registry/template/fixture and placeholder validation; exact query, mutation and oracle counts; reference-fault rejection; exact-head probe with a different seed and workload dimensions; Python unit discovery and `cargo test --offline`.

Acceptance: result line includes SHA, seed, workload dimensions, counts, machine context, distributions and claim limits. Measurements are observations from one bounded run; do not assert speed thresholds or an adaptive winner.

Limits: partial R03 evidence only. This compares primary-key B-tree operations with a vector scan; it does not implement adaptive index selection, secondary indexes, a native Lens, cutover, SQL, disk persistence, SQLite comparison or production behavior. No dependencies or production changes.
