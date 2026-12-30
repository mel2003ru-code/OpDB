# TASK-185 — M6 Persistent B-tree get: report pages read per point lookup

## Goal
PersistentBTree::get walks from the published root to a leaf but returns only Option<Vec<u8>>, so callers cannot observe how many pages a point lookup touched. Add a public get_with_page_count(&mut self, key: &[u8]) -> Result<(Option<Vec<u8>>, usize)> that performs the same descent and counts each page read, and reimplement get on top of it so both paths share one traversal. Keep the existing get signature, error behavior, poisoning rules and on-disk format unchanged.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_185_btree_persistent_get_page_count.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add pub fn get_with_page_count(&mut self, key: &[u8]) -> Result<(Option<Vec<u8>>, usize)> on PersistentBTree in rust/opdb-core/src/btree_persistent.rs. It must call ensure_healthy first, start at the published root, and increment the page counter once per read_page call along the descent. It returns Ok((Some(value), n)) for a present key, Ok((None, n)) for an absent key, and propagates storage errors exactly as get does, poisoning the tree on a storage failure. get must delegate to get_with_page_count and return only the value. Integration tests through public APIs must show: a single-leaf tree returns page count 1 for hit and miss; a multi-level tree returns a count equal to the root-to-leaf depth and strictly greater than 1; the count is identical for repeated lookups of the same key; a lookup after a batch that grows the tree reports the new depth; and a lookup on a poisoned tree still returns the same error as get. No BTreeMap or other container may be introduced into the lookup path, and no private fields may be required by the tests.

## Measurement
The new Rust integration test asserts the returned page count from get_with_page_count against the tree depth observed via public APIs: 1 for a single-leaf tree, depth d > 1 for a tree built by enough puts to split, and equality between the count and the number of pages reported by range_with_page_count for a single-key range containing the key. It also asserts get and get_with_page_count return identical values and errors across hit, miss, and poisoned cases.

Run full offline Rust and Python suites. Record raw evidence and limits.
