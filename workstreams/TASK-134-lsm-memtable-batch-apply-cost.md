# TASK-134 — M6 LSM memtable batch apply: measure one-pass vs per-op cost

## Goal
Test the falsifiable hypothesis that applying a write batch to the LSM memtable in one pass (Memtable::apply) is measurably cheaper than calling Memtable::put/delete per operation, and that the saving grows with batch size. Build a bounded in-crate experiment (test-only, no public API change) that constructs identical batches of N=1, 8, 64, 512 ops over a fixed key space, applies each batch both ways to fresh Memtable instances, and records wall-clock time and Memtable::approx_bytes. Report the per-op vs one-pass ratio and whether the one-pass path is at least 1.2x faster at N=512. Also check that both paths yield identical Memtable::get results and identical iter() output for every key, including overwrites and deletes within one batch.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_134_lsm_memtable_batch_apply_cost.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
A new test module in rust/opdb-core/src/lsm/memtable.rs (cfg(test), no public signature changes) must: (1) for each batch size in [1, 8, 64, 512], build the same Vec<Op> and apply it via Memtable::apply and via a loop of Memtable::put/Memtable::delete; (2) assert Memtable::get returns the same Option<Option<&[u8]>> for every key in the batch and Memtable::iter() yields the same ordered (key, value) sequence, including a batch with duplicate keys, an overwrite, and a delete of a key inserted earlier in the same batch; (3) assert Memtable::len and Memtable::approx_bytes are equal between the two paths; (4) assert an empty batch leaves is_empty() true and len() 0 on both paths; (5) record timings and print a summary line per batch size with the ratio. Failure cases: a batch containing a delete of a never-inserted key must yield get() == Some(None) on both paths; a batch of only deletes must keep len() consistent with the number of distinct keys. The experiment must be deterministic in its assertions (timings reported, not asserted, except the 1.2x threshold at N=512 which is reported as a pass/fail line, not a hard test failure). Compare results against an independent BTreeMap oracle.

## Measurement
Run cargo test -p opdb-core lsm::memtable -- --nocapture on the exact base SHA. Capture the printed table of batch size, per-op ns, one-pass ns, ratio, and approx_bytes for both paths. Hypothesis is supported if the one-pass/per-op ratio at N=512 is <= 0.83 (one-pass at least 1.2x faster) and approx_bytes is identical at every size; falsified if the ratio is >= 1.0 or approx_bytes differs. Record the full output in the task notes.

Run full offline Rust and Python suites. Record raw evidence and limits.
