# TASK-136 — M6 LSM memtable batch apply: one BTreeMap pass with duplicate-key collapse

## Goal
Make Memtable::apply(&mut self, ops: &[Op]) apply a whole write batch in a single pass over the batch instead of one BTreeMap lookup/insert per op, while preserving exact per-op semantics: later ops in the batch win over earlier ones for the same key, a delete followed by a put yields the put, a put followed by a delete yields a tombstone, and approx_bytes/len stay consistent with the final map state. No change to Memtable::new, put, delete, get, iter, len, is_empty, approx_bytes signatures or to any on-disk format.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/memtable.rs. Add only rust/opdb-core/tests/task_136_lsm_memtable_batch_apply_btreemap.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Memtable::apply keeps its exact public signature and remains the only entry point changed. Implementation must collapse the batch into a single BTreeMap pass: for each key in ops only the last op is materialized, so a batch of N ops on K distinct keys performs at most K map mutations. Acceptance tests: (1) apply(&[]) is a no-op and leaves len()==0; (2) apply with repeated keys matches the sequential put/delete loop result for get, iter order, len and approx_bytes; (3) put-then-delete leaves a tombstone visible via get(key)==Some(None) and iter(); (4) delete-then-put leaves the value; (5) a batch mixing puts and deletes over 1_000 keys yields identical iter() output to per-op application; (6) approx_bytes after apply equals the value computed by applying the same ops one at a time. Failure cases: empty batch, all-delete batch, single-key batch with 100 ops, and a batch whose final op for a key is a delete must all behave exactly as the per-op path. No public API, format, trust model or protected file changes.

## Measurement
Bounded in-crate test (no SQLite comparison; the benchmark pipeline owns that): build a Memtable and apply a batch of 10_000 ops over 1_000 distinct keys, repeated 20 times, and assert the collapsed path performs at most 1_000 map mutations per batch (counted via a test-only counter or by asserting the resulting len/approx_bytes match the per-op reference). Compare wall time of apply vs the equivalent put/delete loop on the same ops and record the ratio; the task passes if the collapsed path is not slower and the mutation count bound holds. Also assert the per-op reference and collapsed path produce byte-identical iter() output.

Run full offline Rust and Python suites. Record raw evidence and limits.
