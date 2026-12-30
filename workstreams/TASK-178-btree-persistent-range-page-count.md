# TASK-178 — M6 Persistent B-tree range_with_page_count: prune subtrees outside bounds

## Goal
PersistentBTree::range_with_page_count currently walks every page whose separator interval overlaps the requested bounds, so a narrow range in a large tree still reads and counts most of the tree. Change the range walk to skip any child subtree whose separator interval cannot contain a key in [lower, upper], so the returned page count reflects only pages actually visited for the range. Keep the returned rows, ordering, inverted-bound behavior (empty rows, zero pages), and error/poisoning semantics unchanged.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_178_btree_persistent_range_page_count.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add an integration test using only public APIs (PersistentBTree::create, batch, range_with_page_count, range, get, entries). Build a tree with enough keys to span multiple internal pages (e.g. 2000 sequential keys with 64-byte values). Assert: (1) range_with_page_count(Some(k), Some(k)) returns exactly the one matching row and a page count strictly less than the page count of range_with_page_count(None, None); (2) the page count for a narrow range is at most the tree height plus a small constant, and is strictly smaller than the count for a full scan; (3) rows and order from range_with_page_count equal range for the same bounds, including empty ranges, inverted bounds (Some(b), Some(a) with a > b) returning (empty, 0), and bounds outside the key space; (4) after a range call, get and entries still return the same data (no poisoning). Compare results against an independent BTreeMap oracle.

## Measurement
From the integration test, record the usize page count returned by range_with_page_count for a full scan (None, None) and for a single-key range on the same tree. The improvement is confirmed when the single-key page count is strictly less than the full-scan page count and no larger than the tree height plus a small constant, while returned rows are identical to range().

Run full offline Rust and Python suites. Record raw evidence and limits.
