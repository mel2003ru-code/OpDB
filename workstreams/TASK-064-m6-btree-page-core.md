# TASK-064 — M6 Rust B-tree logical page core

Goal: introduce a real in-memory paged B-tree for ordered point reads and traversal, as the first stage of M6 stage 2.

Scope: `rust/opdb-core` only; standard library only. Use the logical page model in `docs/BTREE_DESIGN.md`: byte-ordered keys and values, page arena, configurable minimum degree, top-down split, replacement on duplicate keys, point lookup, length, and full ordered iteration. This task does not define or write a persistent format and does not change LSM behavior.

Required tests:
- Compare the tree after each operation with an independently updated `BTreeMap<Vec<u8>, Vec<u8>>`.
- Force root, leaf, and multi-level splits with a small degree and ascending, descending, and deterministic shuffled keys.
- Cover replacement, empty and binary keys/values, and positive and negative lookups.
- Include one separately authored exact-head check with a second degree and uneven key lengths.

Acceptance: ordinary repository Python tests and `cargo test --offline`; all task tests pass; no dependencies or protected files changed. Report that this is in-memory only and unbenchmarked.

Limits: no delete, bounded range scan, disk persistence, WAL, crash recovery, concurrency, SQL, benchmark, or production claim. Those belong to later tasks and owner decisions as described in `docs/BTREE_DESIGN.md`.
