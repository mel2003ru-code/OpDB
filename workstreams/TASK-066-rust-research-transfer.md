# TASK-066 — Rust Core research adapter for ordered-key model

Goal: make one real Rust-engine research hypothesis available to the existing cycle, using the B-tree's supported ordered-key operations and an independent `BTreeMap` oracle.

Scope: implement `R-RUST-04` for B-tree inserts, replacements, point reads, and bounded range scans; register it in `research/hypotheses.json`; add positive and deliberate model-fault controls; report exact seed, SHA, counts, command, and limits. Keep the existing Python research probes and LSM R-RUST-01/02/03 separate.

Mapping to R01–R10: this probe contributes evidence to R03 (ordered key index behavior) and R10 (model-based correctness). It does not claim adaptive index selection, Lens, aggregate caching, physical I/O, page-cache behavior, Reflex, concurrent transactions, crash recovery, tail-latency, or autonomous operations. Reuse existing Rust evidence for R06's exclusive directory lock, R07's LSM crash/recovery and R10's WAL corruption/model fuzz; do not rerun those suites as new results in this task. Keep R01, R02, R04, R05, R08, and R09 marked unsupported for Rust Core until the engine exposes those behaviors or the owner scopes a meaningful experiment.

Required tests:
- Fixed-seed generated operations compared after every step with an independent `BTreeMap` model, including point reads and inclusive ranges.
- A deliberate fault added only to the reference model must be rejected with a mismatch diagnostic.
- Verify registry/template metadata, exact placeholder count, and positive/negative harness results.

Acceptance: ordinary Python tests and `cargo test --offline`; the rendered Rust template has the four required placeholders, runs offline, emits a machine-readable result line, and exits nonzero on an injected mismatch. No paid services, extra dependencies, production access, or unsupported PASS claims.

Limits: this is a deterministic model probe for the in-memory B-tree, not a performance, SQL, disk, concurrency, crash, or production-readiness result. It covers only the R03/R10 mapping above.
