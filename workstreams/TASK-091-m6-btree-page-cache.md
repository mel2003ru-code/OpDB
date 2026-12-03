# TASK-091 — connect the real bounded cache to persistent B-tree queries

## Goal and prerequisite
After TASK-090 is DONE, native get/range queries can opt into its real bounded
page cache. Keep all existing defaults, format, locking and durability checks.

## Build
- Change only existing `rust/opdb-core/src/btree_manifest.rs` and
  `rust/opdb-core/src/btree_persistent.rs`; add one new TASK-091 test file.
- Add `configure_page_cache(policy: CachePolicy, budget_bytes: usize)` and
  `page_cache_stats() -> PageCacheStats` to RootPublisher and PersistentBTree,
  delegating to the existing PageStore cache. Use its types and counters.
- RootPublisher configuration must honor its failed state; PersistentBTree
  configuration must honor poisoned-state checks. A failed
  cache configuration must preserve the prior cache and committed data.
- Existing point/range and full-tree integrity traversal must reach the same
  PageStore reader; never create a second cache implementation or bypass CRC.
- No changes to the default disabled cache, page planner, codec, file format,
  commit acknowledgements, snapshot ownership or existing tests.

## Independent tests
- Build real persistent split trees using puts/batches. Compare every cached
  and uncached point/range answer to a separately updated BTreeMap, including
  empty/binary keys, missing bounds and multiple seeds.
- Show actual repeated get/range hits and lower PageStore file-read counts,
  with allocated cache bytes within the configured budget. Never equate these
  counters to device reads or whole-process RAM.
- Mutate and reopen with FIFO/LRU and confirm current committed values; cache
  contents are disposable, never the only copy of acknowledged data.
- Warm caches then corrupt/truncate the real file; detect faults rather than
  return stale data. Verify oversized rejected writes, injected publication
  failure, poisoned configuration and ordinary restart behavior.
- Full Python/Rust exact-HEAD suites, green CI, extra independent probe.

## Measurement and limits
On one host/profile use identical verified real get/range traces with disabled,
FIFO and LRU cache. At least 15 fresh alternating pairs, retain raw times, read
operations, cache counters/budget, input seeds, SHA and commands. Include cache
metadata/decoder costs; negative outcomes are valid. No SQLite or SSD speedup
claim from this narrow experiment. Standard library only, about 600 added
lines including tests, one PR, no protected files or process-only changes.
