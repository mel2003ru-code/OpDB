# TASK-072 — Rust R03 dynamic secondary-index lifecycle probe

Goal: transfer the existing deterministic R03 dynamic-index/oracle workload from SQLite to actual Rust B-tree operations while keeping the secondary index explicitly test-only.

Workload: seed 300 primary rows across six tenants and 40 buckets; run 240 deterministic upsert/delete/no-op steps and indexed aggregate queries. Build the secondary B-tree at steps 32 and 158, drop it at step 95, maintain it for mutations while present, and use the primary B-tree scan while absent. Compare the authoritative primary tree and any active secondary tree against an independent `BTreeMap` after every step; compare each aggregate to a full oracle scan. Include a deliberate oracle-fault control.

Required checks: template registry/fixture/placeholders; exact operation, lifecycle, query and oracle-row counts; fault rejection; separately authored exact-head check with another seed, operation count and tenant count; Python unit discovery and `cargo test --offline`.

Acceptance: the result contains candidate SHA, seed, workload parameters, exact counts and scope limits. Both the indexed and scan paths must be exercised; each index create/drop/rebuild and each query must preserve oracle equality.

Limits: partial R03 evidence only. The secondary index is a research-harness B-tree; this does not add engine secondary indexes, query planning, adaptive cutover, SQL, disk persistence or production behavior. No dependencies or production changes.
