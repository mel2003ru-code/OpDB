# TASK-091: opt-in real cache in persistent point and range queries

RootPublisher and PersistentBTree now expose configuration/statistics by delegating
into the existing PageStore cache. Defaults, CRC checks, disk bytes, locking and
write acknowledgements are unchanged. Failed publishers and poisoned trees reject
configuration; rejected budgets preserve previous cache and committed data.

## Reproduction and provenance

Measured source: `9921cad112692c715cf1c6f4746cfc040bfe0fa6`. Later evidence commits preserve these Rust files
byte-for-byte; raw canonical source-file SHA256 values are in TASK-091-raw.json.

```sh
cd rust/opdb-core
cargo test --offline --test task_091_persistent_page_cache -- --nocapture
```

Office Ryzen 5 5500U / Ubuntu 24.04 WSL2 / Rust 1.100.1, debug build.
WSL: 4 GiB / 2 vCPUs. Measurement unit: 600 MiB, CPU quota 65% of one CPU,
64 tasks maximum, no network/credentials/Windows mounts. This integration target
runs ordinary parallel tests: other correctness tests may contend for resources.

One deterministic immutable split tree: 162 rows, seed 91097, empty/binary keys,
values of 72..82 bytes plus boundary records. Each sample has the same 64 queries:
48 point reads and 16 inclusive ranges; every answer is checked against a separate
input-derived BTreeMap inside timing. Open-time validation and cache setup are
excluded. Fifteen pairs alternate order [disabled,FIFO,LRU] / [LRU,FIFO,disabled].
These are 45 fresh handles/cache states in one process on the same file, not fresh
processes or cold-device runs. OS cache state is uncontrolled.

## Observations

| Mode | Median ms / 64 queries | Hits | Page-file read operations | Allocated slot bytes |
| --- | ---: | ---: | ---: | ---: |
| Disabled | 24.662 | 0 | 296 | 0 |
| FIFO, 32 slots | 29.907 | 273 | 23 | 131,328 |
| LRU, 32 slots | 23.813 | 273 | 23 | 131,328 |

All 45 raw samples are retained. The trace fits both caches; FIFO/LRU have identical
counts and no evictions here. The real workload reaches PageStore: hits plus misses
remain 296, read operations equal misses, and cached operations fall to 23.
This does not establish a general timing speedup; FIFO was slower in this run.
No SQLite, SSD I/O, whole-engine RAM or production performance claim follows.
Metadata checks and normal page decoding/CRC remain inside every read, including hits.

The allocation bound is PageStore slot capacity including bookkeeping. It excludes
constant fields, allocator rounding, existing page-offset indexes and decoded output.
Atomic configuration may temporarily hold old plus new reservations. See TASK-090.md.

## Correctness and remaining limits

Five new tests exercise actual split trees against BTreeMap, multiple seeds,
point/range/missing/inverted bounds, mutations and reopen/default-off, budget edges,
rejected oversized records/configurations without file/generation changes, corruption
and truncation after warming, publication faults and persistent poison/failure states.
They first failed on the old tree implementation because query cache APIs were absent,
then passed with the delegation. An uncommitted additional probe passed on three other
seeds, with exact oracle answers, mutation/reopen, operation reduction, truncation
and failed RootPublisher configuration. Probe SHA256:
`2fe63045e853d3ecd9b489ee22d0f5143357c3b157e7b976179d223911ab2b4d`.

The free author did not produce an acceptable implementation. This patch and its
independent oracle tests were prepared by the interactive engineer; it is not evidence
of successful autonomous code authorship. Full final-HEAD suites, repeated measurements,
CI and acceptance review are mandatory before merge. Concurrent snapshots, native Lens,
adaptive indexes and Reflex/Cost Guard remain separate unfinished work; R04 stays PARTIAL.
