# TASK-084 — M6 persistent B-tree bounded range pruning

Goal: stop decoding all reachable pages for every small range query. Bound
the traversal by page separator keys while preserving inclusive lexicographic
byte-key results, immutable disk pages, and EveryBatch publication.

## Implementation
- Change only the experimental Rust persistent B-tree range traversal.
- At each internal page skip children whose strict separator interval cannot
  intersect the requested [lower, upper] inclusive byte-key range.
- Return internal separator records in their correct sorted position.
- Make the number of disk pages actually visited measurable via
  `range_with_page_count`; no stopwatch or speedup claim from counts alone.
- Keep reversed bounds empty, no reads; empty tree yields empty results.
- Preserve all v0 page, manifest, synchronization, locking and recovery rules.
- No changes to protected files, LSM, Lens, on-disk format or dependencies.

## Acceptance and independent checks
- Compare every returned key/value to a separately updated Rust BTreeMap;
  include empty/binary keys, inclusive separator equality, nonexistent keys,
  unbounded, reversed and narrow intervals.
- Build a >180-record multi-level on-disk tree; demonstrate a single-key
  range visits less than half the pages read by an unbounded range.
- Rebuild via COW delete/replacement, prove the old committed page-file
  prefix is unchanged, close/reopen and recheck all point-width ranges.
- Independently authored exact-HEAD review probe using different keys and
  boundaries, with `REVIEW_PROBE_PASS` on genuine cargo test.
- Full exact-head cargo --offline + Python unittest CI and protected-files
  must pass before merge. Rebenchmark against SQLite only using real paired
  measurements; do not infer latency from page-read counts.
- This is a read optimization only: no claim about writes, power-loss
  reliability, SQL, or production performance.
