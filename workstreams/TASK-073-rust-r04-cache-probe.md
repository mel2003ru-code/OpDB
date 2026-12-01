# TASK-073 — Rust R04 FIFO/LRU lookup-trace probe

Goal: transfer the bounded FIFO/LRU comparison to a Rust research harness while exercising actual Rust B-tree point lookups and checking each returned value against an independent `BTreeMap`.

Workload: seed `key_groups * 32` fixed-width keys (2,048 in the registered run); generate up to 20,000 deterministic accesses with phase-local hot groups and occasional broad random accesses; map each key to a synthetic group of eight adjacent keys; run FIFO and LRU models at fixed capacity 16. Compare the live deque-based counters with a separately implemented vector reference pass. Include a reference-model fault control.

Required checks: template registry/fixture/placeholders; exact access, B-tree-oracle and cache hit/miss counts; positive and negative controls; exact-head probe using a different seed and access count; Python unit discovery and `cargo test --offline`.

Acceptance: result includes SHA, seed, workload dimensions, machine context, B-tree oracle count, FIFO/LRU hits and misses, and explicit limits. Both policies must stay within capacity and each hit/miss total must equal the number of accesses.

Limits: partial R04 evidence only. Groups of adjacent keys are synthetic and are not Rust B-tree page identifiers; this is not an engine cache or eviction implementation and does not measure RAM, physical I/O, or production performance. No dependencies or production changes.
