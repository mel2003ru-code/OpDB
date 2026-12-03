# TASK-085 — M6 faster atomic batch mutation preparation

Goal: avoid repeated O(n) inserts/removes into a sorted Vec for every
unordered key mutation in a batch, without changing the persistent v0
B-tree representation or its publication protocol.

## Implementation
- Preserve the exact sequential last-mutation-wins semantics for duplicate
  binary keys inside one `batch`: Put replaces, Delete removes, and Delete
  followed by Put recreates the key.
- Sort the in-memory mutation references by byte key and original position,
  keep the last mutation for each key, then merge with the existing ordered
  records in one forward pass. Target O(m log m + n + m) CPU preparation for
  n existing keys and m mutations, before the unchanged COW page rebuild.
- Preserve prevalidation of oversized records before any durable changes.
- Preserve single writer, EveryBatch fsync ordering, same COW pages, page
  CRC, manifest, recovery and fail-closed poisoning. Do not touch LSM/Lens,
  protected paths, disk format, dependencies or SQL.

## Acceptance and independent checks
- Compare ordered entries, point reads and inclusive ranges after reopen
  to a separately updated std::collections::BTreeMap that applies the
  *original mutation sequence* (not the sorted/coalesced result).
- Test 1500 deterministic shuffled Put/Delete mutations, duplicate keys,
  empty keys/values, replace/delete/reinsert chains, reopen every batch.
- Test oversized input aborts before any bytes or manifest change; test
  injected fault before rename poisons handle and reopens prior state.
- Confirm full exact-head Python and cargo --offline CI, protected-files
  success and independently authored different-seed review test.
- Complexity reduction is algorithmic; do not claim measured speedups
  without separate honest paired benchmark results.
