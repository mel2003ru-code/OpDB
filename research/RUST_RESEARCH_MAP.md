# R01–R10 mapping to Rust Core

Status as of Rust Core with the in-memory B-tree, LSM stage 1 and experimental persistent COW B-tree v0, without a query language. A `PARTIAL` row is evidence for the named narrow behavior; it does not close the original research question. Rust and Python/SQLite results remain separate. TASK-090 adds a real bounded PageStore page cache; persistent-tree query controls (TASK-091) and concurrent B-tree snapshots are not yet implemented.

| Research | Rust Core status | Evidence or missing capability |
| --- | --- | --- |
| R01 repeated computation, CPU and throughput | PARTIAL | `R-RUST-06` measures a bounded test-only incremental tenant-sum model versus repeated B-tree scans through mutations; no native Lens or broad CPU/throughput study. |
| R02 physical reads, bytes written and amplification | PARTIAL | `R-RUST-07` counts bounded WAL record and SSTable logical bytes through flush/compaction; no physical I/O counters or SSD amplification claim. |
| R03 adaptive indexes and Lens | PARTIAL | `R-RUST-04` checks ordered B-tree point/range behavior against `BTreeMap`; `R-RUST-08` compares bounded B-tree point/range and update observations with linear scans; `R-RUST-09` checks test-only secondary-index create/drop/rebuild and query maintenance against an independent oracle; no engine adaptive selection, native Lens, or cutover. |
| R04 RAM, cache and eviction | PARTIAL | `R-RUST-10` drives the actual Rust B-tree with oracle-checked accesses and compares test-only FIFO/LRU models over synthetic key groups; TASK-090 adds an opt-in actual 4096-byte PageStore FIFO/LRU cache, slot-allocation bounds and verified file-operation counts (see `docs/benchmarks/TASK-090.md`); query-level cache controls remain TASK-091. No physical I/O or whole-engine RAM measurement. |
| R05 changing workloads and Reflex | PARTIAL | `R-RUST-11` checks a synthetic phase-change admission guard against independent prefix recomputation; no Rust query optimizer, engine predictor, Reflex control, or SSD prefetch. |
| R06 concurrent transactions | PARTIAL | R-RUST-13 checks four competing LSM writers and the reopened counter. LSM and persistent B-tree writers remain exclusive. Read-only fixed-root snapshots were separately approved by the owner on 2026-12-03 (Issue #43, comment 7391350736), but are not implemented yet. |
| R07 crash recovery | PARTIAL | LSM kill/recovery and manifest-interruption tests (TASK-052/TASK-054); persistent B-tree synchronized COW root publication, reachable-page validation and process-kill tests (TASK-079..081/TASK-086). These are bounded experimental Unix tests, not a production durability guarantee. |
| R08 tail latency | PARTIAL | `R-RUST-05` measures verified in-memory B-tree point/range p50/p95/p99 in one deterministic run; no rebuild blocking, OS-cache or production tail-latency study. |
| R09 autonomous operations | PARTIAL | R-RUST-14 compares a test-only admission decision to fixed expectations and checks native B-tree lookup or scan results. Engine resource admission is unsupported. |
| R10 correctness and safety | PARTIAL | LSM model fuzz (TASK-062), WAL/SSTable corruption coverage (TASK-059/TASK-061), B-tree model probe `R-RUST-04`, and R01 aggregate oracle `R-RUST-06`; no universal proof. |

`R-RUST-04` checks B-tree model correctness and maps only to R03/R10. `R-RUST-05` measures a bounded in-memory B-tree read workload and maps narrowly to R08. `R-RUST-06` checks a research-only incremental aggregate model against a full independent oracle and maps partially to R01/R10; it is not an engine Lens API. Existing evidence is reused; these tasks do not repeat LSM crash, corruption, or model-fuzz suites. Unsupported topics remain visible rather than being reported as PASS.


R-RUST-07 adds partial R02 evidence from bounded Rust LSM logical-file accounting; physical device I/O and SQLite comparisons remain unsupported.
R-RUST-08 adds bounded R03 evidence for primary-key lookup/range and update cost versus a vector scan. It reports one-run observations only; it does not implement adaptive selection, a secondary index, or a native Lens.
R-RUST-09 ports the dynamic index lifecycle workload to Rust B-trees; its secondary index exists only in the research harness and does not imply a query planner or engine feature.
R-RUST-10 ports the deterministic FIFO/LRU reference-model comparison to Rust while driving actual B-tree lookups; that harness cache remains a synthetic model. Separately, TASK-090 implements real PageStore caching; R04 remains PARTIAL until the remaining native and measurement gaps are addressed.
R-RUST-11 ports the bounded synthetic phase-change prediction guard to Rust and checks every decision against independent prefix recomputation; confidence and cost thresholds are assumed, so R05 remains partial and no engine predictor or Reflex behavior is claimed.
R-RUST-12 ports the original R10 split-range signed SUM to native B-tree range reads, retaining duplicate tenant/bucket rows and checking an independent flat row oracle. R10 remains PARTIAL.

NOT_IMPLEMENTED denotes an unsupported research track. PARTIAL indicates only the named behavior was exercised.
