# TASK-070 — Rust R02 logical LSM write bytes

Goal: measure bounded logical write-byte accounting for the existing Rust LSM under deterministic overwrites and compaction, contributing partial evidence to R02.

Workload: create an isolated temporary database, seed 1,100 deterministic key/value rows, apply two rounds of 180 deterministic updates to a 64-key hot set, flush after each round, then compact. Compare the full key/value state with an independent BTreeMap after each phase. Report WAL record bytes, SSTable output bytes for each flush and compaction, compaction input bytes, submitted key/value bytes, and logical write amplification. Verify reopen preserves the oracle state. Include a reference-model fault control.

Required checks: exact counts and byte accounting, reproducible seed, bounded temporary filesystem only, fault injection rejected, template registry/fixture/placeholder validation, Python unit discovery, cargo test --offline, and a separate exact-head check with another seed.

Limits: file sizes and WAL/SSTable logical bytes are not physical device I/O; no physical read counters, index/no-index comparison, SQLite comparison, production workload, or speed claim. This is partial R02 evidence only; no engine format/API changes.
