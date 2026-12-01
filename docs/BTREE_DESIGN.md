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

## Persistence decision: owner-approved 2026-12-01

The owner authorizes a separate **experimental** persistent Rust B-tree v0. This supersedes the earlier undecided persistence boundary; in-memory B-tree, LSM and Lens remain unchanged. The on-disk format has **no cross-version compatibility promise**. Never reuse or reinterpret LSM/Lens files.

- Pages are fixed at **4096 bytes**, use **little-endian** integer fields, explicit format versions and a **CRC32 per page**. TASK-077 establishes the initial page encoding and validates decoded structure. Its codec is not yet a durable B-tree and does not publish roots.
- New pages are **copy-on-write**. Published pages are immutable; physical storage and page IDs come in TASK-078.
- Root publication is by a separate **versioned manifest** holding generation, root page ID and checksum. TASK-079 must write new pages, synchronize data, write and synchronize a temporary manifest, atomically rename it, and synchronize the containing directory, in that order. Never acknowledge an EveryBatch write before this sequence finishes. An ambiguous I/O failure poisons the writer and requires close/recovery; no optimistic retry or success claim.
- TASK-080 reopens and validates all reachable pages, generation and root references; damaged committed data is an error, never silently replaced with an empty database. Unpublished orphan pages may be ignored only when provably unreachable. Test corruption and process termination at commit boundaries.
- TASK-081 integrates immutable page rebuilding and atomic operations into the existing logical B-tree semantics. Single owner/writer only; **no WAL**, MVCC, concurrent snapshots or SQL in v0. No in-place edits of published pages.
- TASK-082 runs reproducible independently verified SQLite comparison on the same host/workloads and records actual results. No speed claim before then.

**Portability:** atomic rename and directory synchronization must be verified for supported filesystems before claiming the EveryBatch crash contract. Unsupported or uncertain platforms must fail closed rather than report durable success. TASK-077 alone makes no crash-durability claim.

## Staged implementation

| Task | Scope | Acceptance |
| --- | --- | --- |
| TASK-064 | In-memory page arena, split, insert, lookup, length, ordered traversal | Differential model tests; forced multi-level splits; no dependency changes |
| TASK-065 | Inclusive bounded range iterator | Differential range tests over generated and boundary cases |
| TASK-066 | R01–R10 Rust research adapters against the implemented Rust Core | Each adapter names its actual feature and independent oracle; unsupported SQL/index/transaction behaviors remain `NOT_IMPLEMENTED`; positive and fault-injection negative controls |
| TASK-077 | Validated 4096-byte disk page codec | Independent model, CRC corruption and real-file roundtrip |
| TASK-078 | Append-only COW disk page storage | Read/reopen and damaged/truncated page tests |
| TASK-079 | Versioned root manifest and EveryBatch publication | Exact sync ordering, failure injection, fail-closed |
| TASK-080 | Reachable-page recovery | Crash/kill and corrupt-root/page tests |
| TASK-081 | Integrate B-tree get/put/delete with persistent root | Differential traces and restart tests |
| TASK-082 | Compare to SQLite on repeatable point/range workloads | Raw samples, matching durability and machine metadata |

Each implementation task stays within the repository's PR size limit and uses its own exact-head tests. The B-tree remains experimental; the measured LSM remains the only published Rust storage comparison until a separate read benchmark is executed.
