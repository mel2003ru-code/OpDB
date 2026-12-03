# TASK-090 — bounded real page cache for the persistent B-tree

## Goal
Make repeated native B-tree reads reuse actual encoded disk pages under an
explicit cache RAM budget. This is engine functionality, not a key-group model.
Keep the single-writer v0, format, locking, publication and recovery unchanged.

## Build
- Add a std-only FIFO/LRU cache keyed by real page IDs to PageStore; retain
  fixed 4096-byte encoded page buffers, not unbounded decoded heap graphs.
- Default cache disabled for compatibility. This first slice implements the
  real PageStore component; TASK-091 then connects the controls to persistent
  B-tree queries. Do not claim completion of the full cache integration here.
- Keep production code in existing `rust/opdb-core/src/btree_disk.rs`; add one
  new `rust/opdb-core/tests/task_090_*.rs`. No new module or lib.rs change.
- Public API: `CachePolicy::{Fifo,Lru}`,
  `PageStore::configure_cache(&mut self, policy: CachePolicy, budget_bytes: usize)
  -> Result<(), PageStoreError>` and `PageStore::cache_stats(&self)
  -> PageCacheStats`. Stats public usize fields: `budget_bytes`, `allocated_bytes`,
  `slot_bytes`, `capacity_pages`, `cached_pages`; u64 fields: `hits`, `misses`,
  `evictions`, `page_file_reads`. Count one attempted full-page read operation,
  not kernel syscalls or device reads. State that open-time scanning is setup.
- Successful configuration resets counters and contents. Zero or less than
  one slot disables cache allocation. Reject budgets above 64 MiB with an
  existing Io/InvalidInput error; do not add a new public error variant. A
  rejected configuration preserves previous state. No allocation before bounds
  checking. Counters saturate rather than overflow.
- Bound allocated cache slots including per-slot bookkeeping. Report capacity,
  allocated slot bytes, hits, misses, evictions and actual file-read operations.
  Count actual Vec.capacity()*size_of::<Slot>(), not requested length. State
  constant/allocator overhead and the existing offsets map separately; this
  is a cache allocation bound, not a whole-engine RAM limit. Do not call file
  reads SSD I/O. Failed stores cannot be revived by cache configuration.
- Validate cached bytes using the ordinary decoder on every return. Never
  bypass CRC, page-ID, generation/topology or poison checks. Cache admission
  occurs only after successful validation of real reads.
- Preserve existing corruption detection: invalidate on own append and cheap
  file length/mtime/Unix ctime changes; bypass caching where a reliable basic
  fingerprint is unavailable. External raw writers remain outside ADR-006's
  single-writer contract; do not claim authentication of forged timestamps.
- Check the fingerprint before a hit and before/after a miss. Changes invalidate
  all cached pages. If the before/after stamp differs or is unknown, never
  admit those read bytes under the after stamp. Admit only after normal decode
  and requested-page-ID validation. Invalidate before an actual append write
  attempt; keep failed-store checks ahead of any cache access.
  No pinning, prefetch threads, snapshots, changed disk bytes,
  dependencies, write buffering or reduced durability.

## Required tests
- Actual PageStore append/read/sync/reopen results equal independently encoded
  expected pages. Use multiple seeds, binary/empty keys and values; cached and
  uncached configurations must return identical bytes and decode results.
- Real PageStore traces match a separate plain Python FIFO/LRU model for hit,
  miss and eviction counts. Demonstrate different FIFO/LRU behavior on a trace
  where recency matters, and fewer file reads for repeated real page accesses.
- Zero budget, below-one-slot budget, boundary capacity, failed configuration,
  read errors, unknown IDs, corrupted cached bytes and unchanged ownership.
  Test private cache corruption in a small inline cfg(test) module in the
  changed source file; do not expose a production debug/corruption API.
- Modify/truncate the real file after warming the cache; a fresh query must
  detect corruption rather than serve stale bytes. Existing corruption tests
  and full ordinary parallel Rust tests remain unchanged and passing.
- RAM allocation never exceeds its documented slot budget as accesses grow.
  Full Python suite, exact-HEAD CI and a separately authored extra probe.

## Measurement
Use identical real page files and read traces with disabled/FIFO/LRU cache and
bounded capacities. Publish all raw counts, input seeds, cache allocated bytes,
elapsed samples (at least 15 fresh paired runs), machine/profile/SHA/commands.
Verify every answer first; disclose metadata and decoder work on cache hits.
No device-I/O, whole-process RAM or broad speedup claim from cache counters.

## Limits
One PR, about 600 added lines including new tests. No protected files, process
gates, default behavior changes or durable-format/ownership architecture change.
