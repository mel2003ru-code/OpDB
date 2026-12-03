# TASK-086 — M6 persistent B-tree path-only COW replacement

## Goal

Reduce persistent page writes for a **single replacement of an existing
key**: instead of rebuilding every page of the sorted tree (TASK-081),
copy only the modified node and its ancestors along the search path.
This changes real engine behavior; it is not an instrumentation or
process-only task. No unmeasured speed claims.

## Scope and implementation

- Introduce a private path-copy fast path in
  `rust/opdb-core/src/btree_persistent.rs` for exactly one
  `Mutation::Put(key, value)` when the key already exists and each
  replacement page can be encoded in the existing v0 4096-byte format.
  This includes replacement of records stored in internal pages.
- Read/validate the root-to-key path, plan all modified nodes and byte
  sizes without touching persistent data, then allocate fresh page IDs
  and append modified pages bottom-up. Unchanged subtrees keep the same
  immutable page IDs, including pages from earlier generations.
- Publish **only** by the existing RootPublisher EveryBatch sequence:
  data fsync, temporary manifest fsync, atomic rename, parent directory
  fsync, acknowledgment. On uncertain append/sync/rename I/O, poison
  the writer, keep the old acknowledged root recoverable, and prohibit
  an optimistic retry. No in-place edits or new on-disk fields.
- If key is absent, any page would overflow, or a change requires
  structural splits, use the existing fully verified rebuild path.
  Preserve strict uniform leaf depth and separator ordering.
- Keep batch semantics for zero or multiple operations unchanged.
  Retain `get`, `range`, restart recovery and single-writer rules.
- Standard library only, about 600 changed lines including tests.
  Do not modify protected files, LSM, Lens, SQL, disk codec, format,
  manifest contract, or existing tests.

## Acceptance

- Independently update a standard-library
  `BTreeMap<Vec<u8>, Vec<u8>>` from the original input operations;
  compare full traversal, point/range results, and reopened trees after
  repeated replacement of leaf keys **and** internal separator keys.
- Prove published page-file bytes are a preserved prefix after each
  acknowledged update. Inspect old/new root reachability: unchanged
  child IDs remain unchanged, modified path pages receive new IDs,
  and older-generation referenced pages are accepted on recovery.
- With at least 180 keys over several levels, a single replacement
  appends no more pages than the path length, significantly fewer than
  an unoptimized full rebuild. Report concrete page counts and raw
  appended bytes, not a fictional elapsed-time speedup.
- Test replacement with binary and empty keys/values, both shorter
  and larger encodings, unsupported oversized values, and fallback
  on a page overflow. Existing batch duplicate/delete semantics pass.
- For each named failure-injection boundary, the acknowledged prior
  root survives a fresh reopen and the old writer fails closed;
  include a real subprocess SIGKILL during publication.
- Full exact-head Python unittest, cargo test --offline,
  independent separately authored different-input model probe,
  protected-files PASS and real original logs before merge.
- Follow with a **separate** honest paired SQLite WAL/FULL vs Rust
  EveryBatch benchmark (>=15 fresh pairs/cell) after correctness,
  clearly reporting any regression. This task itself does not
  assert speedup on unmeasured workloads.

## Non-goals

No general insertion/deletion path-copy or split/merge algorithm yet.
No MVCC, concurrent snapshots, WAL, SQL, production durability or
power-loss guarantee. Do not weaken existing CI acceptance.
