# TASK-135 — M6 M6 LSM: apply a write batch to the memtable in one pass

## Goal
Make Memtable::apply(&mut self, ops: &[Op]) apply a whole batch in a single pass over ops instead of delegating each op to put/delete, so a batch of N ops costs one pass and one BTreeMap lookup per distinct key rather than N separate lookups. Keep the existing public signature and the exact observable semantics of applying ops in order: later ops on the same key win, a delete leaves a tombstone visible to get as Some(None), and len()/approx_bytes() match the per-op path. Do not change the memtable's public API, the WAL, the manifest, or any on-disk format.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/memtable.rs. Add only rust/opdb-core/tests/task_135_lsm_memtable_batch_apply_one_pass.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Memtable::apply keeps its exact signature pub fn apply(&mut self, ops: &[Op]) and no other public item in lsm/memtable.rs changes. For every ops slice, the resulting map state equals the state produced by calling put/delete for each op in order: get(key) returns the same Option<Option<&[u8]>>, iter() yields the same key order and values, len() and approx_bytes() are equal. Duplicate keys in one batch collapse to the last op, including put-then-delete and delete-then-put. An empty ops slice is a no-op. A batch of only deletes on absent keys leaves len() unchanged. The implementation performs at most one BTreeMap entry lookup per distinct key in the batch, verified by a test that counts lookups through a test-only wrapper or by asserting the single-pass structure in review. Existing memtable tests and the whole-LSM differential tests pass unchanged.

## Measurement
Add a bounded in-crate test that builds batches of 1, 16, 256 and 4096 ops over a memtable preloaded with 4096 keys, with 50% duplicate keys, and compares apply(ops) against a per-op put/delete loop on a second memtable: assert identical get/iter/len/approx_bytes. Record wall time for both paths over 200 repetitions and report the median ratio; the task is met when the one-pass path is not slower than the per-op path and the lookup count per distinct key is 1. Failure cases to cover: empty batch, all-duplicate batch, delete of a missing key, and a batch whose last op on a key is a delete.

Run full offline Rust and Python suites. Record raw evidence and limits.
