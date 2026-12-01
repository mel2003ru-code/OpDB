# TASK-068 — Rust B-tree key deletion

Goal: support removing a key from the in-memory B-tree so the Rust research adapter can model update/delete workloads without inventing tombstones.

Behavior: `remove(&[u8]) -> Option<Vec<u8>>` returns the removed value; missing keys are no-ops. Preserve lexicographic ordering, distinct-key length, and subsequent insert/get/range behavior. Rebalance using standard B-tree deletion; page IDs remain stable in the append-only arena, so merged-away pages may remain unreachable. This is memory-only and adds no persistence format.

Required checks:
- Differential insert/remove sequences against an independent `BTreeMap`, after every operation checking length, full ordered entries, point reads and selected inclusive ranges.
- Cover empty/missing keys, replacement then removal, root contraction, predecessor/successor replacement, and minimum degree 2.
- Add a separately authored exact-head probe with another degree and deterministic order.

Acceptance: Python unit discovery and `cargo test --offline` pass in CI; no weakened tests, dependency, disk format or production change. The tree is not claimed crash-safe or persistent.
