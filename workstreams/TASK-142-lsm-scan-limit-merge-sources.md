# TASK-142 — M6 LSM scan_limit: merge sources without per-key full-source rescans

## Goal
Db::scan_limit currently builds one PrefixCursor per SSTable plus a memtable prefix iterator, then on every output key rescans all sources to find the minimum lower_bound and re-prepares each source. For a limit L over S sources this is O(L*S) lower_bound comparisons and repeated prepare_one_block calls. Replace the per-key rescan with a single merge step that advances only the source(s) that produced the chosen key, keeping newest-wins semantics (memtable over tables, newer table over older) and tombstone suppression. No public API, on-disk format, manifest, WAL, or trust-model change.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/db.rs. Add only rust/opdb-core/tests/task_142_lsm_scan_limit_merge_sources.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Integration test through public Db APIs (open, put, delete, flush, set_compaction_trigger(None), scan_limit, scan_all, table_count): (1) with 3+ flushed SSTables holding overlapping prefixes and a memtable overlay, scan_limit(prefix, L) returns exactly the first L live entries of scan_all(prefix) for L in {0,1,2,5,all,all+1}; (2) a key deleted in the memtable or in a newer table is absent and does not consume a limit slot; (3) a key present in an older table and overwritten in a newer table yields the newer value; (4) results are strictly increasing by key and all start with prefix; (5) empty prefix, prefix matching nothing, and limit larger than result count return Ok with correct rows. Existing scan_limit behavior and all current tests must remain unchanged; no BTreeMap-based full materialization is introduced in the scan path.

## Measurement
New Rust integration test in rust/opdb-core/tests using only public Db APIs: build 4 SSTables of 2000 keys each with 50% overlapping prefixes plus 500 memtable puts, then call scan_limit(prefix, 100) 200 times and record elapsed time and table_count. Assert the merged output equals scan_all(prefix).truncate(100) on every call. Report median and p95 latency before/after the change in the PR description; the change is accepted if p95 does not regress and the number of source lower_bound probes per emitted key drops from S to 1 (observable indirectly via latency at S=4).

Run full offline Rust and Python suites. Record raw evidence and limits.
