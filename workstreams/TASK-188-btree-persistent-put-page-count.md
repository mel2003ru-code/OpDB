# TASK-188 — M6 Persistent B-tree put: report pages read per point put

## Goal
PersistentBTree::put currently returns only the previous value and gives callers no visibility into how many pages a point put reads. Add a public put_with_page_count(&mut self, key: Vec<u8>, value: Vec<u8>) -> Result<(Option<Vec<u8>>, usize)> that reports the pages read by the pre-write lookup, mirroring the existing delete_with_page_count and range_with_page_count accounting, without changing put's signature or behavior.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_188_btree_persistent_put_page_count.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add pub fn put_with_page_count(&mut self, key: Vec<u8>, value: Vec<u8>) -> Result<(Option<Vec<u8>>, usize)> on PersistentBTree in rust/opdb-core/src/btree_persistent.rs. It must return the same previous value as put and a page count equal to the number of pages read by the lookup walk (root plus each descended child). put must keep its exact signature and return value. Failure cases: on a poisoned or unhealthy store it returns the same error as put; an empty tree reports 0 pages; a missing key reports the pages walked and inserts the key; an existing key reports the pages walked and replaces the value. A BTreeMap-based integration test through public APIs only must assert counts for empty, single-leaf, and multi-level trees and that a subsequent get observes the new value.

## Measurement
A new Rust integration test using only public PersistentBTree APIs (create, put_with_page_count, get, entries, generation) records the returned page count for: empty tree (expect 0), first insert into a single-leaf tree (expect 1), overwrite of an existing key (expect 1), and a lookup in a tree grown to multiple levels (expect count strictly greater than 1 and equal to the depth walked). The test also asserts the returned previous value matches get before the write and that generation advances by one per put.

Run full offline Rust and Python suites. Record raw evidence and limits.
