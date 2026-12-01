# TASK-065 — M6 Rust B-tree bounded range scan

Goal: add an ordered inclusive range scan to the experimental in-memory B-tree.

Interface: `BTree::range(lower: Option<&[u8]>, upper: Option<&[u8]>) -> Vec<(Vec<u8>, Vec<u8>)>`. Bounds are inclusive. `None` means unbounded. If both bounds exist and lower is greater than upper, return an empty result; equal bounds return that key only if it exists.

Implementation should prune subtrees from separator bounds instead of collecting the entire tree and filtering afterward. Returned key/value pairs are byte-for-byte copies in ascending key order.

Required tests:
- Compare results to a filter over an independently updated `BTreeMap` for unbounded, lower-only, upper-only, two-sided, empty, absent-key, equal, and reversed ranges.
- Generate multiple tree shapes by inserting ascending, descending, and deterministic shuffled keys at small degree; check queries around separators.
- Include a separately authored exact-head probe with a different degree and uneven binary keys.

Acceptance: Python unit discovery and `cargo test --offline` pass on exact HEAD; no dependency or protected-file changes; no persistence or performance claims.

Limits: no deletion, disk format, WAL, crash recovery, concurrency, SQL or secondary index.
