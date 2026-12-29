# TASK-176 — M6 Add configurable cache policy and budget to disk PageStore

## Goal
Expose configure_cache on DiskPageStore so callers can switch Fifo/Lru policies and adjust budget_bytes without rebuilding the store, enabling cache-aware benchmarks and reducing page fault latency under varying workload patterns.

## Scope
Existing source allowed: rust/opdb-core/src/btree_disk.rs. Add only rust/opdb-core/tests/task_176_btree_disk_cache_configuration_optimization.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
BTreeMap<CachePolicy, usize> tracking configured policies and budgets after each configure_cache call, with a public fn cache_config(&self) -> &BTreeMap<CachePolicy, usize> accessor.

## Measurement
Record cache_stats().miss_rate and cache_stats().bytes_cached before and after configure_cache calls across sequential benchmarks; delta in miss_rate quantifies policy effectiveness.

Run full offline Rust and Python suites. Record raw evidence and limits.
