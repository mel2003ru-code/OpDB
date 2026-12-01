# TASK-067 — Rust B-tree point/range tail-latency probe

Goal: add a reproducible Rust measurement for B-tree point-read and bounded-range latency, contributing bounded evidence to R08.

Workload: prebuild a deterministic byte-key B-tree and `BTreeMap` oracle; prepare point and inclusive-range traces from the configured seed; time only the B-tree operation; compare each result with the independent oracle outside the timed interval. Report build time separately, per-workload sample count, min, p50, p95, p99, max, total query time, and derived throughput. No performance threshold or comparison with SQLite is part of this task.

Required tests:
- Check exact verified point/range counts and oracle equality for a fixed seed.
- Check percentile ordering and nearest-rank behavior on deterministic samples; never assert wall-clock speed.
- Check the research template's registry entry, placeholders, and rendered fixture.
- Include a separately authored exact-head check with another seed, degree, key count and operation count.

Acceptance: Python unit discovery and `cargo test --offline`; research result names the exact SHA/seed/config, records machine/tool context, and states that timings are one-run indicative observations. No threshold, paid service, dependency, production benchmark, or power-loss claim.

Limits: in-memory B-tree only; does not study rebuild blocking, OS page cache, physical I/O, SQLite, or the full R08 hypothesis. Original R08 remains partial.
