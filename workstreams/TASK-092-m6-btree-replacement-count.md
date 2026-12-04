# TASK-092 — avoid a full-tree count on persistent key replacement

## Goal and prerequisite
After TASK-091, make a successful replacement of one existing key avoid the
full-tree `entries()` traversal currently used only to return the row count.
Keep the public API, on-disk format, commit protocol, cache defaults and
single-writer ownership unchanged. This is a bounded Rust engine change;
concurrent snapshots remain a later, separately approved stage.

## Build
- Change only `rust/opdb-core/src/btree_persistent.rs` and add one new
  `rust/opdb-core/tests/task_092_*.rs` test file.
- Maintain an in-memory count of committed live records in `PersistentBTree`.
  Initialize it correctly on create and reopen using verified committed data.
  A successful batch, put or delete updates it only after publication succeeds.
- Return that count for the existing-key replacement fast path without calling
  `entries()` to count the tree. Preserve the existing return value for every
  public mutation, including empty and repeated-key batches.
- Rejected oversized inputs and failed publication must not acknowledge a new
  count or change committed data. Poisoning and recovery semantics stay intact.
- Do not add a persisted counter, a second cache, dependencies, new writer
  concurrency or changes to protected files.

## Independent tests
- Build real split trees; compare mutation return counts and every live entry
  to a separately maintained `BTreeMap` over several distinct seeds.
- Cover replacement, insertion, deletion, repeated keys within a batch,
  empty/binary keys, empty batch, restart and reopened count reconstruction.
- Verify rejected oversized writes and an injected publication failure leave
  the last acknowledged count and reopened data unchanged.
- Show through real `PageStore` counters that a warmed-cache replacement reads
  only its root-to-key path, rather than a full-tree traversal. Include both
  cache disabled and an enabled bounded policy; never treat counters as SSD
  reads or whole-process RAM.
- Run full Python and ordinary parallel `cargo test --offline` on exact HEAD,
  an additional independent probe with different inputs, and green CI.

## Measurement and limits
In the new integration test, use at least 15 real existing-key replacements of
equal-sized values on a split tree. For each, compare the replacement's
PageStore read-operation delta with a subsequent full `entries()` traversal
on the same tree and assert the former is smaller. Verify every return count
and final answer against the separate map. Print the input seed, source SHA,
host/profile and both operation counts in the PR; rerun the test on exact HEAD.
These are engine page-file read operations, not device reads or a timing claim.
Standard library only, about 600 changed lines including tests, one task PR,
no protected files.
