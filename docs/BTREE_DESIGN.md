# Rust B-tree design (M6 stage 2, experimental)

## Goal and scope

Build an independent Rust B-tree in `opdb-core` for ordered point lookups and range scans. The initial implementation is an in-memory page tree. It establishes page split, separator, lookup, and ordered traversal semantics against a standard-library reference model before any persistent page format is chosen. It is not a replacement for the Lens or the LSM, and it makes no performance claim until measured.

The first workloads are the existing `point_read` and `range_scan` workloads in `docs/benchmarks/README.md`. `bulk_insert`, SQL, secondary indexes, MVCC, concurrent writers, and durable recovery are outside the first implementation.

## Page and tree model

- Keys and values are owned byte arrays. Key order is lexicographic byte order, matching Rust slice ordering and the existing LSM key order.
- Pages are fixed-capacity logical nodes in memory, with a configurable minimum degree `t >= 2`. A node has at most `2t-1` keys; an internal node has at most `2t` children. The root is allowed to be smaller. The initial default degree is 16; tests use small degrees to exercise splits.
- Leaf and internal nodes both hold sorted key/value pairs. Internal nodes also hold child page identifiers, with one more child than key. Page identifiers index an append-only `Vec<Node>` for the lifetime of the in-memory tree; split operations allocate new identifiers and do not move existing nodes.
- Insert uses top-down splitting: a full child is split before descent, so an inserted key is never lost on a partially applied split. Duplicate keys replace the existing value.
- Lookup descends by binary search over stored keys. Range iteration walks internal and leaf entries in key order and returns entries satisfying inclusive optional lower and upper bounds. Empty and reversed ranges return no entries.
- The first slice implements insert, lookup, length, and full ordered iteration. Bounded range iteration follows in a separate slice.

## Correctness checks

Every behavior is compared to an independently updated `std::collections::BTreeMap<Vec<u8>, Vec<u8>>`. Tests cover ascending, descending, shuffled, and duplicate-key insertion; empty and binary keys/values; root and multi-level splits at small degrees; lookup for present and absent keys; and full order. Range tests cover inclusive edges, absent bounds, reversed bounds, and keys around separators. Deterministic generated traces use fixed published seeds. The oracle is updated from input operations, never from B-tree output.

## Persistence boundary

This document defines only the in-memory logical page model. It does not choose file magic, page encoding, checksums, WAL, manifest, recovery, or compatibility policy. Those are an owner decision under the repository's M6 rules. No files are created on disk by the initial B-tree implementation, and no existing LSM/WAL files are read or changed.

## Staged implementation

| Task | Scope | Acceptance |
| --- | --- | --- |
| TASK-064 | In-memory page arena, split, insert, lookup, length, ordered traversal | Differential model tests; forced multi-level splits; no dependency changes |
| TASK-065 | Inclusive bounded range iterator | Differential range tests over generated and boundary cases |
| TASK-066 | R01–R10 Rust research adapters against the implemented Rust Core | Each adapter names its actual feature and independent oracle; unsupported SQL/index/transaction behaviors remain `NOT_IMPLEMENTED`; positive and fault-injection negative controls |
| Follow-up (owner decision) | Durable B-tree pages and recovery | Do not start until the owner selects the file format and crash/durability contract |

Each implementation task stays within the repository's PR size limit and uses its own exact-head tests. The B-tree remains experimental; the measured LSM remains the only published Rust storage comparison until a separate read benchmark is executed.
