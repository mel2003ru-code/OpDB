# TASK-084 — M6 pruned persistent B-tree range traversal

Goal: replace full-tree reads for each narrow ordered range with a
correct, separator-guided traversal that reads only relevant COW pages.
This addresses a measured TASK-082 bottleneck without changing disk
format, root publication or transaction durability.

## Implementation
- Preserve byte-wise sorted ordering and inclusive optional lower/upper
  bounds, including empty bytes, absent bounds and reversed ranges.
- Visit only subtrees whose strict separator ranges intersect the query.
  No in-place changes to published pages, no cache invalidation shortcuts.
- On an actual page error during a relevant read, poison the active
  handle, preserve committed data, and forbid subsequent writes.
- Keep the existing unbounded entries() full scan as the independent
  implementation for whole-tree reads.
- Do not change LSM, Lens, protected files, CRC, B-tree format or
  EveryBatch guarantees. No unmeasured speed or power-loss claim.

## Acceptance
- Unit tests with a synthetic verified B-tree and a counted page loader
  prove equality-only scans read just the root, left bounded scans skip
  unrelated branches, and unbounded scans still visit all pages.
- A separate Rust integration test uses >=100 binary keys and values,
  independent std::collections::BTreeMap comparisons for >=500
  deterministic random inclusive/empty/reversed ranges, mutations and
  reopen; damaged visited page is fail-closed.
- Run exact-head Python and Rust tests, independently authored second
  seed/probe, protected-files check. Record before/after measured
  elapsed samples on matched workload if possible; negative results
  are acceptable. Never infer speedup solely from page count.
