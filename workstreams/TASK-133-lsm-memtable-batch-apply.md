# TASK-133 — M6 M6 LSM: apply a write batch to the memtable in one pass

## Goal
Make Memtable::apply insert or delete every operation in a batch with a single ordered pass over the batch instead of one BTreeMap lookup per operation, so a batch of N operations costs one traversal of the key space rather than N independent lookups. Keep the existing Memtable::apply signature, the last-write-wins rule for repeated keys, and the exact contents and ordering of Memtable::iter, get, len and approx_bytes. Do not change any public signature, the WAL or SSTable format, or the trust model.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/memtable.rs. Add only rust/opdb-core/tests/task_133_lsm_memtable_batch_apply.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Memtable::apply(&mut self, ops: &[Op]) keeps its exact signature and its observable behaviour: for any batch, including repeated keys, deletes of absent keys, and mixed put/delete on the same key, the memtable afterwards holds the same entries as applying the operations one at a time in order, and Memtable::iter yields them in ascending key order. The implementation must not call BTreeMap::get, BTreeMap::insert or BTreeMap::remove once per operation; it must build one ordered view of the batch and merge it into the existing BTreeMap in a single pass, with the last operation for a key winning. Empty batches and batches of one operation must be no-ops or single inserts as before. approx_bytes must stay within the same bound as before for the same final contents. Existing memtable, Db and recovery tests must pass unchanged.

## Measurement
Add a unit test that applies batches of 1, 10, 100 and 1000 operations to a memtable already holding 10000 keys and records the number of BTreeMap lookups performed, counted through a test-only counter or by asserting the call pattern. Pass criterion: lookups per batch are O(1) in the batch size, not O(N). Also assert that a batch with repeated keys and deletes leaves exactly the same entries as the one-at-a-time path, and that an empty batch leaves len and approx_bytes unchanged. Failure cases: a batch that deletes every key, a batch that overwrites the same key many times, and a batch whose keys are already present must all produce identical results to the sequential path.

Run full offline Rust and Python suites. Record raw evidence and limits.
