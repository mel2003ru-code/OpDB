# TASK-069 — Rust R01 repeated aggregate computation

Goal: transfer the bounded R01 update workload to the Rust B-tree using actual Rust engine operations, while clearly separating the test-only derived aggregate from a native engine feature.

Workload: deterministic 150-row initial load and 120 upsert/delete mutations over eight tenants, matching `research/probes_extended.py::r01_repeated_computation`. Encode primary keys and tenant/value payloads as bytes in B-tree; maintain a separate incremental tenant-sum index in the research harness. After every mutation compare all B-tree rows and tenant sums with an independent `BTreeMap` model and full recomputation. Measure build/maintenance cost and repeated direct-scan versus indexed-sum query latency separately, with p50/p95/p99 and counts; do not make a speedup claim from one runner.

Required checks: template registry/fixture/placeholder validation; exact mutation and oracle counts; injected aggregate-model fault must fail; separate exact-head check with another seed and mutation order; Python unit discovery and `cargo test --offline`.

Limits: partial R01 evidence only. The aggregate map is research harness code, not a Lens exposed by OpDB. No SQL, persistence, transaction isolation, disk I/O, production workload, or SQLite comparison is claimed. No changes to existing test files, dependencies or production services.
