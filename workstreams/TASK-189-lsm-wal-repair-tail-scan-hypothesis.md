# TASK-189 — M6 LSM WAL repair: falsifiable hypothesis on full-file rescan cost

## Goal
Test whether repair_wal's cost is dominated by re-reading and re-decoding the entire WAL file rather than by the torn tail itself. Hypothesis: for a WAL with N valid batches plus a torn tail, repair_wal work scales with total file bytes (full read plus decode of every record) and is therefore O(file size) independent of tail length, so doubling valid prefix bytes roughly doubles repair cost while tail length stays fixed. The experiment must be bounded (small fixed batch counts, e.g. 64 vs 128 batches of fixed-size ops, one torn tail) and must not change the on-disk WAL format, public API, or trust model.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_189_lsm_wal_repair_tail_scan_hypothesis.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Using only public APIs (WalWriter::create, WalWriter::append_batch, WalWriter::bytes_written, read_wal, repair_wal, and Db::open/repair where needed), an integration test builds two WAL files: A with 64 valid batches and B with 128 valid batches, each followed by an identical truncated trailing record. It asserts read_wal reports a torn_tail for both, that repair_wal succeeds and returns Ok, that a subsequent read_wal reports no torn_tail and exactly the original batch count, and that bytes_written/valid_end after repair equals the pre-tail valid length. It then records a bounded observable cost proxy (e.g. repaired file length and a coarse timing sample over repeated repair runs on fresh copies) and asserts the proxy for B is not smaller than for A, documenting the measured ratio. Failure cases must be covered: repair_wal on a file with a corrupt (non-torn) record returns an error and leaves the file bytes unchanged; repair_wal on a missing path returns an error; repair_wal on an already-clean WAL is a no-op that preserves bytes. No BTreeMap-based manifest or index structures are required or asserted.

## Measurement
From the new Rust integration test via public APIs only: (1) torn_tail presence before repair and absence after; (2) exact recovered batch count and valid_end/bytes_written equality for both 64- and 128-batch WALs; (3) repaired file length equals valid prefix length in both cases; (4) coarse timing ratio of repair_wal for 128 vs 64 valid batches (median of a small fixed number of runs on fresh copies), reported as the falsification metric: a ratio near 1.0 would falsify the full-rescan hypothesis, a ratio near 2.0 supports it.

Run full offline Rust and Python suites. Record raw evidence and limits.
