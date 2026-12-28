# TASK-169 — M6 LSM compaction merge: falsifiable hypothesis on per-key cursor peek rescans

## Goal
Test a falsifiable hypothesis about lsm::compaction::merge_tables: its loop calls cursor.peek() on every cursor twice per emitted key (once to find the minimum key, once to drop duplicates), so merge work should grow with tables x keys rather than with the number of distinct keys. Build a bounded Rust integration experiment through public APIs only (Db::open, write_batch, flush, set_compaction_trigger, compact, table_count, scan_all, try_get) that measures merge cost as a function of table count and key overlap. The hypothesis is confirmed if, at fixed distinct-key count, doubling the number of overlapping flushed tables roughly doubles the number of cursor peeks implied by the merge loop, and falsified if merge cost stays flat in table count. Do not change the on-disk format, public API, or trust model; report the measured scaling and the falsification outcome.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_169_lsm_compaction_cursor_peek_cost.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add a Rust integration test using only public APIs: Db::open, write_batch, flush, set_compaction_trigger(None), compact, table_count, scan_all, try_get. Build K distinct keys and T overlapping flushed SSTables (each table holding the same key set with a newer value), then compact and assert the merged scan_all output equals the expected newest-wins BTreeMap<Vec<u8>, Vec<u8>> for every (K, T) point. Record a bounded cost proxy observable from public APIs (e.g. elapsed time per compact call and table_count before/after) for T in {2, 4, 8} at fixed K, and assert the proxy is monotone non-decreasing in T. Failure cases must be covered: compaction with fewer than two tables is a no-op (table_count unchanged), a key deleted in the newest table is absent from scan_all after compaction, and try_get returns the newest value for every key. The test must not read private fields or cfg(test) internals.

## Measurement
From the new integration test, report for each (K, T) pair: compact() wall time, table_count before and after, and the number of distinct keys returned by scan_all. Compute the ratio of compact time at T=8 to T=2 at fixed K; the hypothesis predicts a ratio near 4 (linear in table count) while a single-pass merge would stay near 1. Also assert output equality against a BTreeMap reference so any speedup cannot come from wrong results.

Run full offline Rust and Python suites. Record raw evidence and limits.
