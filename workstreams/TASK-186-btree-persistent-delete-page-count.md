# TASK-186 — M6 Persistent B-tree delete: report pages read per delete

## Goal
PersistentBTree::delete currently returns only the removed value, so callers cannot observe how many pages a delete touched. Add a public delete_with_page_count(&mut self, key: &[u8]) -> Result<(Option<Vec<u8>>, usize)> that reports the number of pages read while locating the key, and make delete delegate to it. The count must include every page read by the lookup walk, be 0 when the tree is empty or the key is absent at the root, and stay consistent with the existing get path. No on-disk format, manifest, or trust-model change.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_186_btree_persistent_delete_page_count.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add pub fn delete_with_page_count(&mut self, key: &[u8]) -> Result<(Option<Vec<u8>>, usize)> on PersistentBTree in rust/opdb-core/src/btree_persistent.rs; delete must call it and return only the value. The returned count equals the number of pages read during the key lookup (root page counts as 1; a missing key in a single-leaf tree returns 1; an empty tree created by PersistentBTree::create returns 0). Deleting an absent key returns (None, n) with n >= 1 and leaves generation, entries, and a BTreeMap snapshot of entries unchanged. Deleting a present key returns (Some(old), n) with n >= 1, removes the key, and the subsequent get returns None. A poisoned or failed tree still returns the existing error. Existing delete semantics and all current tests must remain unchanged.

## Measurement
A new Rust integration test in rust/opdb-core/tests uses only public APIs: create a PersistentBTree, insert 200 keys, then call delete_with_page_count on a present key and on an absent key, asserting the returned counts are >= 1 and that the present-key count is <= the absent-key count plus one. It also asserts delete_with_page_count on a freshly created empty tree returns (None, 0), and that a BTreeMap built from entries() before and after an absent-key delete is identical. Failure cases: deleting from a poisoned tree returns Err, and deleting a key twice returns Some then None with both counts >= 1.

Run full offline Rust and Python suites. Record raw evidence and limits.
