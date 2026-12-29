# TASK-177 — M6 Benchmark configurable cache policy and budget on DiskPageStore

## Goal
Measure page cache hit rate and sync overhead under Fifo and Lru policies with varying budget_bytes to validate that configure_cache produces measurable performance differentials on real workloads.

## Scope
Existing source allowed: rust/opdb-core/src/btree_disk.rs. Add only rust/opdb-core/tests/task_177_btree_disk_cache_configuration_benchmark.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
BTreeMap<CachePolicy, (f64, f64)> where key is policy and value is (avg_hit_rate_pct, avg_sync_us)

## Measurement
Run 3 iterations each of 100k put+get cycles with 4 budget levels (64KB, 256KB, 1MB, 4MB) on a populated store; record cache_stats hit/miss counts and sync duration; output JSON with per-policy averages and 95% confidence intervals.

Run full offline Rust and Python suites. Record raw evidence and limits.
