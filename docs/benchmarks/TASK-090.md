# TASK-090: real encoded-page cache, bounded slot allocation

This slice connects FIFO/LRU to actual PageStore reads. PersistentBTree query
configuration is TASK-091 and is not implemented here. Default caching is off.
Pages, allocated IDs, file bytes, locks, CRC and write durability are preserved.

## Reproduce and provenance

Measured code commit: `252bf5ebf14db9b215ba2ed4e46cd10f9de06dea`. Later evidence
commits do not change its Rust source or tests. The raw report includes the
source SHA, source-file SHA256, exact command, compiler and machine metadata.

```sh
cd rust/opdb-core
cargo test --offline --test task_090_page_cache -- --nocapture
```

Office Ubuntu WSL2, Ryzen 5 5500U, Rust 1.100.1, debug profile. WSL is capped
at 4 GiB / 2 vCPUs; the measurement unit used 800 MiB / 100% of one CPU.
The test uses eight actual 4096-byte pages generated with seed 90077 and the
trace `[1,2,1,3,1,2,1,4,1,5]` repeated 100 times. All 1,000 answers per sample
are checked against input-derived expected pages inside the timed interval.

There are 15 alternating pairs of disabled/FIFO/LRU samples: **45 fresh
PageStore handles and cache states in one test process on one immutable file**.
Open-time full-file validation and cache setup are excluded. OS cache state
is uncontrolled. This is not a cold-device or fresh-process benchmark.

## Observed medians and exact per-sample counts

| Mode | Elapsed ms / 1,000 queries | Hits | Page-file read operations | Evictions | Allocated slot bytes |
| --- | ---: | ---: | ---: | ---: | ---: |
| Disabled | 72.957 | 0 | 1,000 | 0 | 0 |
| FIFO, 3 slots | 73.691 | 466 | 534 | 531 | 12,312 |
| LRU, 3 slots | 73.025 | 599 | 401 | 398 | 12,312 |

Every row's counts agree with the separate Python FIFO/LRU model. A read
counter is one attempted full-page file operation, not a kernel-syscall or SSD
counter. Fewer file operations did **not** establish a timing speedup here.
Every hit still performs metadata checks and the ordinary CRC/structure/ID
validation. Lookup and LRU movement are linear in the configured capacity.
No SQLite comparison or broad CPU, device-I/O or whole-engine RAM claim follows.

The budget covers `Vec.capacity() * sizeof(CacheSlot)`, including the ID and
full encoded buffer. It excludes constant fields, allocator rounding, existing
offset indexes and decoded output allocations. Atomic reconfiguration can
temporarily hold old plus new reservations. Budgets over 64 MiB fail before
allocation; zero/sub-slot budgets disable allocation. Failure preserves the
previous cache/statistics/data. Counters saturate.

## Correctness evidence

The new tests failed on old main due to missing actual cache APIs, then passed
with the implementation. Real file tests cover read/reopen, bytes and ID
preservation, cache boundaries, rejected configuration, append invalidation,
outside valid writes/corruption/truncation, poisoned state, and private cached
CRC corruption / unstable or unknown fingerprint admission.
An independently authored disposable probe also passed: three other seeds,
real leaf and branch pages, per-access model/counter equality, ctime-only
invalidation after restoring mtime, valid-CRC wrong ID and reopen/default-off.
Probe SHA256: `0d0b72b119c623cb256b12095d2f4085a6bbcc2d07ea25a6ad6afdca03b7e959`.
File fingerprints are best-effort under the single-writer contract; unchanged
metadata is not authentication against privileged raw writers or media faults.
Final exact-HEAD full suites and green CI are still mandatory before merge.
