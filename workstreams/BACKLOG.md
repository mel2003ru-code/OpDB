# Task queue

Agents take the first `READY` row. Statuses: `READY`, `IN_PROGRESS`,
`DONE`, `BLOCKED_OWNER`. See [AGENTS.md](../AGENTS.md).

| Task | Milestone | Status | Pull request |
| --- | --- | --- | --- |
| [TASK-006 Lens 0.1](TASK-006-lens-0.1.md) | M1 | DONE | #41 |
| [TASK-007 Cheaper batch writes with a Lens](TASK-007-lens-batch-overhead.md) | M2 | DONE | #45 |
| [TASK-009 Cost of overwriting existing keys](TASK-009-lens-overwrite-cost.md) | M2 | DONE | #52 |
| [TASK-010 M2 batch write overhead verification](TASK-010-m2-batch-regression.md) | M2 | DONE | #56 |
| [TASK-011 Remaining Lens batch-write costs](TASK-011-lens-batch-hotspots.md) | M2 | DONE | #58 |
| [TASK-012 M3 atomic persistent Lens prototype](TASK-012-m3-persistent-lens.md) | M3 | DONE | #60 |
| [TASK-013 Reduce persisted Lens write cost](TASK-013-persistent-write-cost.md) | M3 | DONE | #62 |
| [TASK-014 Numeric Lens: sum, min, max](TASK-014-lens-sum-min-max.md) | M4 | DONE | #64 |
| [TASK-015 M5 comparison with plain SQLite](TASK-015-m5-sqlite-comparison.md) | M5 | DONE | #67 |
| [TASK-016 Reduce numeric Lens write cost](TASK-016-numeric-write-cost.md) | M2 | DONE | #70 |
| [TASK-017 Reduce numeric Lens rebuild time](TASK-017-numeric-rebuild-cost.md) | M3 | DONE | #73 |
| [TASK-018 Rust storage v0 (experimental)](TASK-018-rust-storage-v0.md) | M6 | DONE | #77 |
| [TASK-019 Rust exclusive store access](TASK-019-rust-exclusive-access.md) | M6 | DONE | #80 |
| [TASK-020 Rust crash/torn-write recovery](TASK-020-rust-crash-recovery.md) | M6 | DONE | #83 |
| [TASK-021 Measured cost of Rust v0](TASK-021-rust-v0-measurements.md) | M6 | DONE | #87 |
| [TASK-022 Numeric Lens value-index deletion](TASK-022-m2-value-index-delete.md) | M2 | BLOCKED_OWNER | closed #94 |
| [TASK-023 M4 min/max after deleting the current extreme](TASK-023-m4-minmax-after-extreme-delete.md) | M4 | BLOCKED_OWNER | abandoned, see PROGRESS.md |
| [TASK-026 M6 Rust: atomic write batches](TASK-026-m6-rust-atomic-batch.md) | M6 | BLOCKED_OWNER | abandoned, see PROGRESS.md |
| [TASK-024 M4 sum at signed 64-bit limits and on overflow](TASK-024-m4-sum-int64-limits.md) | M4 | DONE | #116 |
| [TASK-025 M2 failed mixed batch leaves Source and Lens unchanged](TASK-025-m2-mixed-batch-rollback.md) | M2 | DONE | #107 |
| [TASK-077 Rust B-tree 4096-byte disk page codec](TASK-077-m6-btree-page-codec.md) | M6 | DONE | #224 |
| [TASK-078 Rust B-tree append-only disk page storage](TASK-078-m6-btree-disk-pages.md) | M6 | DONE | #238 |
| [TASK-079 Rust B-tree atomic root publication](TASK-079-m6-btree-manifest.md) | M6 | DONE | #240 |
| [TASK-080 Rust B-tree validated crash recovery](TASK-080-m6-btree-recovery.md) | M6 | DONE | #241 |
| [TASK-081 Rust B-tree persistent operations](TASK-081-m6-btree-persistent-ops.md) | M6 | DONE | #242 |
| [TASK-082 Rust B-tree vs SQLite benchmark](TASK-082-m6-btree-sqlite-benchmark.md) | M6 | DONE | #243 |
| [TASK-083 Rust B-tree byte-aware page planning](TASK-083-m6-btree-byte-aware-pages.md) | M6 | DONE | #244 |
| [TASK-084 Rust B-tree bounded range pruning](TASK-084-m6-btree-pruned-range.md) | M6 | DONE | #245 |
| [TASK-085 Rust B-tree batch mutation merge](TASK-085-m6-btree-batch-merge.md) | M6 | DONE | #246 |
| [TASK-027 M3 damaged stored Lens metadata is detected at open and rebuilt](TASK-027-m3-stored-lens-damage.md) | M3 | DONE | #247 |
| [TASK-086 Rust B-tree path-only COW replacement](TASK-086-m6-btree-cow-path-put.md) | M6 | DONE | #249 |
| [TASK-087 M6 paired B-tree replacement vs SQLite benchmark](TASK-087-m6-btree-replacement-benchmark.md) | M6 | DONE | #251 |
| [TASK-089 M6 release B-tree ownership despite duplicated descriptors](TASK-089-m6-btree-lock-drop.md) | M6 | DONE | #255 |
| [TASK-088 M6 bit-identical faster page CRC32](TASK-088-m6-btree-crc32.md) | M6 | DONE | #254; no general codec speedup demonstrated |
| [TASK-090 M6 bounded real FIFO/LRU page cache](TASK-090-m6-page-cache.md) | M6 | DONE | #257 |
| [TASK-091 M6 page cache in persistent B-tree queries](TASK-091-m6-btree-page-cache.md) | M6 | DONE | #259 |
| [TASK-092 M6 persistent B-tree replacement count without full traversal](TASK-092-m6-btree-replacement-count.md) | M6 | DONE | #262 |
| [TASK-093 M6 immutable page offset index](TASK-093-frozen-index.md) | M6 | DONE | #264 |
| [TASK-094 M6 positional verified page reads](TASK-094-positional.md) | M6 | DONE | #266 |
| [TASK-095 M6 immutable shared page readers](TASK-095-page-reader.md) | M6 | DONE | #269 |
| [TASK-096 M6 pinned published roots](TASK-096-pinned-root.md) | M6 | DONE | #271 |
| [TASK-028 M6 Rust: encode and decode a write batch](TASK-028-m6-rust-batch-codec.md) | M6 | DONE | #121 |
| [TASK-029 M4 caller-defined grouping, groups appearing and disappearing](TASK-029-m4-custom-grouping.md) | M4 | DONE | #122 |
| [TASK-031 M6 Rust: list all live entries in key order](TASK-031-m6-rust-entries.md) | M6 | DONE | #123 |
| [TASK-030 M2 order of operations inside one batch](TASK-030-m2-batch-semantics.md) | M2 | DONE | #125 |
| [TASK-033 M6 Rust: write a compacted copy of a store](TASK-033-m6-rust-compact-to.md) | M6 | DONE | hand-written |
| [TASK-056 M6 Rust: a key or value longer than u32 is an error, not a silent truncation](TASK-056-m6-rust-length-check.md) | M6 | DONE | hand-written, see PR |
| [TASK-032 M3 rebuild and reopen keep the answers](TASK-032-m3-rebuild-reopen.md) | M3 | DONE | #135 |
| [TASK-034 M2 an invalid batch is rejected and changes nothing](TASK-034-m2-input-validation.md) | M2 | DONE | #139 |
| [TASK-035 M5 benchmark core: data, timing, SQLite contender](TASK-035-m5-bench-core.md) | M5 | DONE | hand-written |
| [TASK-036 M5 benchmark: OpDB Source and numeric Lens contenders](TASK-036-m5-bench-opdb-contenders.md) | M5 | DONE | hand-written |
| [TASK-037 M5 benchmark: range scan and filter workloads](TASK-037-m5-bench-range-filter.md) | M5 | DONE | hand-written |
| [TASK-038 M5 benchmark: transactions, rollback, crash recovery](TASK-038-m5-bench-transactions.md) | M5 | DONE | hand-written |
| [TASK-039 M5 publish the first benchmark table (manual run on VPS1)](TASK-039-m5-publish-first-benchmark.md) | M5 | WAITING (manual; TASK-035..038 are merged, run when VPS1 is quiet) | — |
| [TASK-040 M6 Rust LSM implementation tasks L01..L15 (see docs/LSM_DESIGN.md)](TASK-040-m6-rust-lsm-tasks.md) | M6 | WAITING | modules in rust/opdb-core/src/lsm; sandbox and controller allow them |
| [TASK-041 M6 stage 2: paged B-tree design](TASK-041-m6-btree-design.md) | M6 | DONE | #200 |
| [TASK-042 M6 Rust LSM L01: module skeleton and sync policy](workstreams\TASK-042-m6-lsm-l01-skeleton.md) | M6 | DONE | #146 |
| [TASK-043 M6 Rust LSM L02: memtable](workstreams\TASK-043-m6-lsm-l02-memtable.md) | M6 | DONE | hand-written |
| [TASK-044 M6 Rust LSM L03: WAL writer](workstreams\TASK-044-m6-lsm-l03-wal-writer.md) | M6 | DONE | hand-written |
| [TASK-045 M6 Rust LSM L04: WAL reader, replay and torn-tail repair](workstreams\TASK-045-m6-lsm-l04-wal-reader.md) | M6 | DONE | hand-written |
| [TASK-046 M6 Rust LSM L05: Db over memtable and WAL](workstreams\TASK-046-m6-lsm-l05-db-wal.md) | M6 | DONE | hand-written |
| [TASK-047 M6 Rust LSM L06: SSTable writer](workstreams\TASK-047-m6-lsm-l06-sstable-writer.md) | M6 | DONE | #166 |
| [TASK-048 M6 Rust LSM L07: SSTable reader and corruption detection](workstreams\TASK-048-m6-lsm-l07-sstable-reader.md) | M6 | DONE | hand-written |
| [TASK-049 M6 Rust LSM L08: flush memtable to SSTable with a manifest](workstreams\TASK-049-m6-lsm-l08-flush.md) | M6 | DONE | hand-written |
| [TASK-050 M6 Rust LSM L09: reads across memtable and several SSTables](workstreams\TASK-050-m6-lsm-l09-read-path.md) | M6 | DONE | hand-written |
| [TASK-051 M6 Rust LSM L10: size-tiered compaction](workstreams\TASK-051-m6-lsm-l10-compaction.md) | M6 | DONE | hand-written |
| [TASK-057 M6 manifest durability and uncertain publication](TASK-057-m6-manifest-durability.md) | M6 | DONE | #188 |
| [TASK-058 M6 WAL fail-closed after uncertain I/O](TASK-058-m6-wal-fail-closed.md) | M6 | DONE | #189 |
| [TASK-059 M6 SSTable complete byte-corruption sweep](TASK-059-m6-sstable-full-sweep.md) | M6 | DONE | #190 |
| [TASK-060 M6 exclusive database directory ownership](TASK-060-m6-lsm-exclusive-access.md) | M6 | DONE | #192 |
| [TASK-061 M6 WAL v1 protected record framing](TASK-061-m6-wal-v1.md) | M6 | DONE | #193 |
| [TASK-052 M6 Rust LSM L11: recovery of orphans and half-finished flush or compaction](workstreams\TASK-052-m6-lsm-l11-recovery.md) | M6 | DONE | #194 |
| [TASK-053 M6 Rust LSM L12: prefix scan over memtable and SSTables](workstreams\TASK-053-m6-lsm-l12-scan.md) | M6 | DONE | #195 |
| [TASK-062 M6 Rust LSM L13: whole-LSM differential research](TASK-062-m6-l13-model-verification.md) | M6 | DONE | #196 |
| [TASK-054 M6 Rust LSM L14: kill test under EveryBatch](workstreams\TASK-054-m6-lsm-l14-kill-test.md) | M6 | DONE | #197 |
| [TASK-055 M6 Rust LSM L15: bulk-insert example for the benchmark](workstreams\TASK-055-m6-lsm-l15-bulk-example.md) | M6 | DONE | #198 |
| [TASK-063 M6 LSM bulk benchmark publication](TASK-063-m6-lsm-benchmark-publication.md) | M6 | DONE | #199 |
| [TASK-064 M6 Rust B-tree logical page core](TASK-064-m6-btree-page-core.md) | M6 | DONE | #201 |
| [TASK-065 M6 Rust B-tree bounded range scan](TASK-065-m6-btree-range.md) | M6 | DONE | #202 |
| [TASK-066 Rust Core research adapter for ordered-key model](TASK-066-rust-research-transfer.md) | M6 | DONE | #203 |
| [TASK-067 Rust B-tree point/range tail-latency probe](TASK-067-rust-btree-latency.md) | M6 | DONE | #204 |
| [TASK-068 Rust B-tree key deletion](TASK-068-rust-btree-delete.md) | M6 | DONE | #206 |
| [TASK-069 Rust R01 aggregate maintenance model](TASK-069-rust-r01-aggregate.md) | M6 | DONE | #209 |
| [TASK-070 Rust R02 logical LSM write-byte probe](TASK-070-rust-r02-logical-write-bytes.md) | M6 | DONE | #211 |
| [TASK-071 Rust R03 primary-index cost probe](TASK-071-rust-r03-index-cost.md) | M6 | DONE | #213 |
| [TASK-072 Rust R03 dynamic index lifecycle probe](TASK-072-rust-r03-index-lifecycle.md) | M6 | DONE | #215 |
| [TASK-073 Rust R04 FIFO/LRU lookup-trace probe](TASK-073-rust-r04-cache-probe.md) | M6 | DONE | #217 |
| [TASK-074 Rust R05 synthetic prediction admission probe](TASK-074-rust-r05-prediction-probe.md) | M6 | DONE | #219 |
| [TASK-075 Rust R10 split-range SUM](TASK-075-rust-r10-sum.md) | M6 | DONE | #221 |
| [TASK-076 R06 competing writers and R09 cost guard](TASK-076-r06-r09.md) | M6 | DONE | #222 |
| [TASK-097 M2 comparable batch-write baseline](TASK-097-m2-batch-baseline.md) | M2 | DONE | #274 |
| [TASK-098 M2 repeated-key batch validation cost](TASK-098-m2-batch-key-validation.md) | M2 | DONE | #277 |
| [TASK-099 M2 repeated-key Lens group work](TASK-099-m2-batch-group-cost.md) | M2 | DONE | #278 |
| [TASK-100 M2 group cardinality batch costs](TASK-100-m2-group-cardinality.md) | M2 | DONE | #280 |
| [TASK-101 M2 mixed batch write cost](TASK-101-m2-mixed-batch-cost.md) | M2 | DONE | #281 |
| [TASK-102 M2 batch commit amortization](TASK-102-m2-batch-amortization.md) | M2 | DONE | #283 |
| [TASK-103 M2 homogeneous Source batches](TASK-103-m2-source-batch.md) | M2 | DONE | #285 |
| [TASK-104 M6 concurrent pinned root reads](TASK-104-m6-concurrent-pinned-roots.md) | M6 | DONE | #288 |
| [TASK-105 M6 pinned roots across publication failures](TASK-105-m6-pinned-failure-boundaries.md) | M6 | DONE | #289 |
| [TASK-106 M6 LSM reads after ownership release](TASK-106-m6-lsm-closed-reads.md) | M6 | DONE | #291 |
| [TASK-107 M6 LSM flush crash boundaries](TASK-107-m6-lsm-flush-boundaries.md) | M6 | DONE | #292 |
| [TASK-108 M6 avoid repeated B-tree open traversal](TASK-108-btree-open-traversal.md) | M6 | DONE | #295 |
| [TASK-109 M6 share paths for B-tree batch replacements](TASK-109-btree-batch-replacements.md) | M6 | BLOCKED_OWNER | #296 |
| [TASK-110 M6 limited scans across overlapping SSTables](TASK-110-lsm-multiple-sst-scan.md) | M6 | DONE | #298 |
| [TASK-111 M6 compaction crash boundaries with live WAL](TASK-111-lsm-compaction-failures.md) | M6 | DONE | #299 |
| [TASK-113 M6 B-tree cache with a larger working set](TASK-113-btree-cache-working-set.md) | M6 | DONE | #301 |
| [TASK-114 M6 compaction across overlapping table generations](TASK-114-lsm-compaction-overlap.md) | M6 | DONE | #302 |
| [TASK-115 M6 pinned B-tree roots under distinct cache budgets](TASK-115-btree-pinned-cache-budgets.md) | M6 | DONE | #304 |
| [TASK-116 M6 sustained LSM mixed workload and recovery](TASK-116-lsm-sustained-mixed-workload.md) | M6 | DONE | #306 |
| [TASK-117 M6 verify ranges across pinned B-tree roots](TASK-117-btree-pinned-range-graphs.md) | M6 | DONE | #307 |
| [TASK-118 M6 ordered recovery of live WAL segments](TASK-118-lsm-live-wal-order.md) | M6 | DONE | #309 |
| [TASK-119 M6 B-tree variable-size mutation recovery](TASK-119-btree-variable-mutations.md) | M6 | DONE | #310 |
| [TASK-120 M6 preserve recovery files on corrupt live WAL](TASK-120-lsm-fail-closed-orphans.md) | M6 | DONE | #312 |
| [TASK-121 M6 repeated B-tree publication recovery](TASK-121-btree-repeated-publication-failures.md) | M6 | DONE | #313 |
| [TASK-122 M6 indexed SSTable reads under block corruption](TASK-122-lsm-sstable-corrupt-reads.md) | M6 | DONE | #315 |
| [TASK-123 M6 fail closed on a torn non-newest WAL](TASK-123-lsm-older-torn-wal.md) | M6 | DONE | #317 |
| [TASK-124 M6 B-tree batch validation and duplicate keys](TASK-124-btree-batch-atomic-validation.md) | M6 | DONE | #318 |
| [TASK-125 M6 preserve recovery files when a listed SST is invalid](TASK-125-lsm-listed-table-fail-closed.md) | M6 | DONE | #320 |
| [TASK-126 M6 pinned B-tree snapshot index budget after COW](TASK-126-btree-snapshot-index-budget.md) | M6 | DONE | #321 |
| [TASK-127 M6 preserve recovery files on invalid LSM manifest](TASK-127-lsm-manifest-fail-closed.md) | M6 | DONE | #323 |
| [TASK-128 M6 current LSM and SQLite paired baseline](TASK-128-m6-current-lsm-sqlite-baseline.md) | M6 | DONE | #325 |
| [TASK-129 M6 native B-tree cache cost study](TASK-129-m6-native-cache-cost-study.md) | M6 | DONE | #326 |
| [TASK-130 M6 M6 B-tree batch put: one path copy per batch instead of per key](TASK-130-m6-btree-batch-put-path.md) | M6 | BLOCKED_OWNER | Split into TASK-131 |
| [TASK-131 M6 B-tree single-leaf batch replacements](TASK-131-btree-single-leaf-batch-replacements.md) | M6 | BLOCKED_OWNER | Bounded attempts exhausted |
| [TASK-132 M6 LSM memtable prefix range scans](TASK-132-lsm-memtable-prefix-range.md) | M6 | DONE | #330 |
| [TASK-133 M6 M6 LSM: apply a write batch to the memtable in one pass](TASK-133-lsm-memtable-batch-apply.md) | M6 | BLOCKED_OWNER | #332, review rejected |
| [TASK-134 M6 LSM memtable batch apply: measure one-pass vs per-op cost](TASK-134-lsm-memtable-batch-apply-cost.md) | M6 | DONE | #334 |
| [TASK-135 M6 Native LSM point-read study vs SQLite](TASK-135-native-lsm-point-read-study.md) | M6 | DONE | #337 |
| [TASK-136 M6 LSM memtable batch apply: one BTreeMap pass with duplicate-key collapse](TASK-136-lsm-memtable-batch-apply-btreemap.md) | M6 | BLOCKED_OWNER | #344 closed; CI red: measurement slower than per-op |
| [TASK-137 M3 external Source write while closed is detected at open and rebuilt](TASK-137-m3-external-source-write-detection.md) | M3 | BLOCKED_OWNER | #345 closed; attempt limit |
| [TASK-138 M6 M6 LSM SSTable point lookup: binary search the index instead of scanning every entry](TASK-138-lsm-sstable-point-get-binary-search.md) | M6 | BLOCKED_OWNER | invalid premise |
| [TASK-139 M6 LSM compaction merge cost: falsifiable hypothesis on merge_tables allocation and scan work](TASK-139-lsm-compaction-merge-cost-hypothesis.md) | M6 | DONE | #348 |
| [TASK-140 M6 LSM SSTable point lookup: binary search the index instead of scanning every entry](TASK-140-lsm-sstable-point-get-binary-search.md) | M6 | BLOCKED_OWNER | duplicate of dead TASK-138 |
| [TASK-141 M6 LSM compaction: single-pass k-way merge instead of BTreeMap materialization](TASK-141-lsm-compaction-single-pass-merge.md) | M6 | DONE | #351 |
| [TASK-142 M6 LSM scan_limit: merge sources without per-key full-source rescans](TASK-142-lsm-scan-limit-merge-sources.md) | M6 | BLOCKED_OWNER | #353 closed; follow-up revision limit |
| [TASK-143 M6 LSM scan_all: merge SSTable and memtable sources in one pass instead of BTreeMap materialization](TASK-143-lsm-scan-all-merge-sources.md) | M6 | BLOCKED_OWNER | bounded candidate and compiler recovery exhausted |
| [TASK-144 M6 LSM scan_limit: falsifiable hypothesis on per-key source rescans](TASK-144-lsm-scan-limit-source-merge-hypothesis.md) | M6 | BLOCKED_OWNER | #357 closed; follow-up revision limit |
| [TASK-145 M6 M6 B-tree batch: copy-on-write path for inserts and deletes](TASK-145-btree-batch-insert-cow-path.md) | M6 | BLOCKED_OWNER | bounded candidate and compiler recovery exhausted |
| [TASK-146 M3 Source generation counter and triggers for external writes](TASK-146-source-generation-triggers.md) | M3 | BLOCKED_OWNER | attempt_limit |
| [TASK-147 M3 NumericTruthStore detects stale Source generation and rebuilds the Lens](TASK-147-numeric-lens-stale-generation-detection.md) | M3 | BLOCKED_OWNER | attempt_limit; replaced by TASK-154 |
| [TASK-148 M3 PersistentTruthStore detects stale Source generation and rebuilds the Lens](TASK-148-persistent-lens-stale-generation-detection.md) | M3 | DONE | #383 (manual implementation; acceptance and open/write overhead verified in #406). Preserve #377 attempt history. |
| [TASK-149 M3 Source generation counter and triggers for external writes](TASK-149-source-generation-counter.md) | M3 | BLOCKED_OWNER | attempt_limit; replaced by TASK-153 |
| [TASK-150 M6 M6 LSM SSTable block cache: reuse decoded blocks across point gets](TASK-150-lsm-sstable-block-cache.md) | M6 | DONE | #366 |
| [TASK-151 M6 LSM SSTable point get: skip decoding the whole block when the key is absent](TASK-151-lsm-sstable-point-get-block-skip.md) | M6 | DONE | #368 |
| [TASK-152 M6 LSM scan_all: merge prefix sources in one pass instead of BTreeMap materialization](TASK-152-lsm-scan-all-prefix-btreemap.md) | M6 | BLOCKED_OWNER | blocked; PR #374 closed and bounded attempts exhausted |
| [TASK-153 M3 Source generation counter and triggers for external writes (retry)](TASK-153-source-generation-counter-v2.md) | M3 | DONE | #375 |
| [TASK-154 M3 NumericTruthStore detects stale Source generation and rebuilds the Lens (retry)](TASK-154-numeric-lens-stale-generation-detection-v2.md) | M3 | DONE | #383 (manual implementation; acceptance and open/write overhead verified in #406). Preserve #378 attempt history. |
| [TASK-155 M6 M6 B-tree batch: copy-on-write path for delete-only batches](TASK-155-btree-batch-delete-cow-path.md) | M6 | DONE | Merged in #384, manual implementation. Excluded from autonomous counts. |
| [TASK-156 M6 LSM SSTable iter_all: reuse cached blocks instead of re-reading every block](TASK-156-lsm-sstable-iter-all-block-cache.md) | M6 | BLOCKED_OWNER | invalid premise: iter_all already uses cached_block; zero miss delta after warm cache |
| [TASK-157 M6 Pinned B-tree root range scan with page-count accounting](TASK-157-btree-pinned-range-page-count.md) | M6 | BLOCKED_OWNER | bounded candidate attempts exhausted: model test missing BTreeMap oracle; manual/owner decision needed |
| [TASK-158 M6 LSM SSTable iter_all: single-pass block scan without per-block cache re-lookup](TASK-158-lsm-sstable-iter-all-single-pass.md) | M6 | BLOCKED_OWNER | Three attempts exhausted per [journal](https://github.com/mel2003ru-code/OpDB/issues/43#issuecomment-8103354691). |
| [TASK-159 M6 LSM SSTable iter_all: falsifiable hypothesis on per-block cache lookup cost](TASK-159-lsm-sstable-iter-all-cache-bypass-hypothesis.md) | M6 | DONE | #388 |
| [TASK-160 M6 Pinned B-tree root full entries scan with page-count accounting](TASK-160-btree-pinned-root-entries-scan.md) | M6 | BLOCKED_OWNER | blocked; agent state blocked_owner |
| [TASK-161 M6 Pinned B-tree root point lookup with page-count accounting](TASK-161-btree-pinned-root-point-get.md) | M6 | BLOCKED_OWNER | blocked; agent state blocked_owner |
| [TASK-162 M6 Pinned B-tree root range scan: reject inverted bounds and count pages on empty ranges](TASK-162-btree-pinned-root-range-bounds.md) | M6 | DONE | #392 |
| [TASK-163 M6 B-tree batch: skip per-key get lookups for put-only batches](TASK-163-btree-persistent-batch-put-lookup.md) | M6 | BLOCKED_OWNER | blocked; agent state blocked_owner |
| [TASK-164 M6 Persistent B-tree put: falsifiable hypothesis on redundant pre-write point lookup](TASK-164-btree-persistent-put-lookup-hypothesis.md) | M6 | DONE | #395 |
| [TASK-165 M6 B-tree publish: validate new pages once instead of re-encoding each page](TASK-165-btree-manifest-publish-validate-once.md) | M6 | BLOCKED_OWNER | blocked; agent state blocked_owner |
| [TASK-166 M6 Persistent B-tree delete of an absent key skips the write path](TASK-166-btree-persistent-delete-missing-noop.md) | M6 | BLOCKED_OWNER | Mixed missing/present delete success conflicts with the atomic failure required by TASK-155. Resolve semantics before retry. |
| [TASK-167 M6 Persistent B-tree entries: reuse the validated open row count instead of a second full walk](TASK-167-btree-persistent-entries-single-walk.md) | M6 | BLOCKED_OWNER | A count cannot supply keys and values. Decide whether retaining full rows in memory is permitted and budgeted. |
| [TASK-168 M6 LSM WAL replay: decode records from one buffered read instead of per-record slicing](TASK-168-lsm-wal-replay-single-read.md) | M6 | BLOCKED_OWNER | Tail slices already borrow. Actual repeated reads are in Db::open outside the allowed scope. See [candidate](https://github.com/mel2003ru-code/OpDB/commit/5a77b770b5ab7fb0677af9ff626767343e5deafb). Preserve BadMagic for zero bytes. |
| [TASK-169 M6 LSM compaction merge: falsifiable hypothesis on per-key cursor peek rescans](TASK-169-lsm-compaction-cursor-peek-cost.md) | M6 | DONE | #401 |
| [TASK-170 M6 B-tree page store open: build offsets and allocation state in one pass](TASK-170-btree-disk-open-single-pass-index.md) | M6 | BLOCKED_OWNER | Negative result: independent lead benchmark median open 5.33 ms vs 5.81 ms baseline (-8.2%, below required -25%); PR #404 closed, test only asserted median > 0. History preserved. |
| [TASK-171 M6 LSM manifest encode: size and write entries in one pass instead of two](TASK-171-lsm-manifest-encode-single-pass.md) | M6 | BLOCKED_OWNER | blocked; agent state blocked_owner |
| [TASK-172 M6 Persistent B-tree batch: validate record sizes once per batch instead of per op](TASK-172-btree-persistent-batch-validate-once.md) | M6 | BLOCKED_OWNER | blocked; agent state blocked_owner |
| [TASK-173 M6 Persistent B-tree put: single COW walk instead of get then batch](TASK-173-btree-persistent-put-single-walk.md) | M6 | BLOCKED_OWNER | blocked; put-walk duplicate; not re-queued automatically |
| [TASK-174 M6 LSM WAL append_batch: falsifiable hypothesis on per-batch record re-encoding](TASK-174-lsm-wal-append-batch-encode-reuse.md) | M6 | DONE | #413 |
| [TASK-175 M6 Persistent B-tree put: single-pass batch walk instead of per-key get then batch](TASK-175-btree-persistent-batch-put-single-pass.md) | M6 | BLOCKED_OWNER | blocked; duplicate of TASK-173 and invalid author attempts |
| [TASK-176 M6 Add configurable cache policy and budget to disk PageStore](TASK-176-btree-disk-cache-configuration-optimization.md) | M6 | DONE | #420 |
| [TASK-177 M6 Benchmark configurable cache policy and budget on DiskPageStore](TASK-177-btree-disk-cache-configuration-benchmark.md) | M6 | READY | |
| [TASK-178 M6 Persistent B-tree range_with_page_count: prune subtrees outside bounds](TASK-178-btree-persistent-range-page-count.md) | M6 | READY | |
| [TASK-179 M6 LSM manifest read: falsifiable hypothesis on per-entry BTreeMap lookup cost](TASK-179-lsm-manifest-read-btreemap-lookup.md) | M6 | READY | |
| [TASK-180 M6 LSM manifest read: decode entries in one pass without per-entry re-slicing](TASK-180-lsm-manifest-read-single-pass-decode.md) | M6 | READY | |
| [TASK-181 M6 B-tree manifest open: build offsets and allocation state in one pass](TASK-181-btree-manifest-open-single-pass.md) | M6 | READY | |
| [TASK-182 M6 LSM compaction merge: single-pass k-way merge without BTreeMap materialization](TASK-182-lsm-compaction-merge-btreemap.md) | M6 | READY | |
| [TASK-183 M6 LSM compaction merge: advance each cursor once per key instead of re-peeking every stream](TASK-183-lsm-compaction-cursor-advance-single-pass.md) | M6 | READY | |
| [TASK-184 M6 B-tree publish: falsifiable hypothesis on per-page re-encode cost in publish](TASK-184-btree-manifest-publish-page-encode-hypothesis.md) | M6 | DONE | #436 |
| [TASK-185 M6 Persistent B-tree get: report pages read per point lookup](TASK-185-btree-persistent-get-page-count.md) | M6 | READY | |
| [TASK-186 M6 Persistent B-tree delete: report pages read per delete](TASK-186-btree-persistent-delete-page-count.md) | M6 | DONE | #439 |
| [TASK-187 M6 Persistent B-tree batch: report pages read per batch](TASK-187-btree-persistent-batch-page-count.md) | M6 | READY | |
| [TASK-188 M6 Persistent B-tree put: report pages read per point put](TASK-188-btree-persistent-put-page-count.md) | M6 | DONE | #443 |
| [TASK-189 M6 LSM WAL repair: falsifiable hypothesis on full-file rescan cost](TASK-189-lsm-wal-repair-tail-scan-hypothesis.md) | M6 | READY | |
| [TASK-190 M6 LSM WAL repair: truncate the torn tail in place instead of rewriting the whole segment](TASK-190-lsm-wal-repair-truncate-in-place.md) | M6 | READY | |
| [TASK-191 M6 Pinned B-tree root: full entries scan with page-count accounting](TASK-191-btree-manifest-pinned-root-entries.md) | M6 | READY | |
| [TASK-192 M6 LSM manifest encode: single pass over entries instead of a sizing pre-walk](TASK-192-lsm-manifest-encode-size-prewalk.md) | M6 | READY | |
| [TASK-193 M6 Pinned B-tree root snapshot: reuse the parent page cache instead of a fresh reader](TASK-193-btree-manifest-pinned-root-snapshot-cache.md) | M6 | READY | |
| [TASK-194 M6 LSM manifest read: falsifiable hypothesis on per-entry allocation and bounds-check cost](TASK-194-lsm-manifest-read-alloc-hypothesis.md) | M6 | READY | |
| [TASK-195 M6 LSM compaction merge: skip exhausted cursors instead of re-peeking every stream](TASK-195-lsm-compaction-skip-empty-cursors.md) | M6 | READY | |
| [TASK-196 M6 Persistent B-tree range scan: prune subtrees outside bounds](TASK-196-btree-persistent-range-bounds-prune.md) | M6 | READY | |
| [TASK-197 M6 B-tree publish: append new pages in one batched write instead of per-page append](TASK-197-btree-manifest-publish-append-batch.md) | M6 | READY | |
| [TASK-198 M6 Pinned B-tree root range scan: report pages read per range](TASK-198-btree-manifest-pinned-root-range-page-count.md) | M6 | READY | |
| [TASK-199 M6 LSM WAL append_batch: falsifiable hypothesis on per-batch write syscall count](TASK-199-lsm-wal-append-batch-single-write.md) | M6 | READY | |
| [TASK-200 M6 LSM WAL append_batch: reuse one record buffer across batches instead of reallocating per batch](TASK-200-lsm-wal-append-batch-encode-buffer-reuse.md) | M6 | READY | |
