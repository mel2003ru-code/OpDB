# TASK-196 — M6 Persistent B-tree range scan: prune subtrees outside bounds

## Goal
PersistentBTree::range_with_page_count currently walks the whole tree and filters keys, so a narrow range still reads every page. Change the internal walk_range to descend only into children whose separator interval can intersect [lower, upper], keeping the existing public signature, the returned (rows, pages) pair, and the inverted-bounds empty result. Pages counted must be exactly the pages actually read, so a narrow range over a multi-level tree reads strictly fewer pages than a full scan while returning identical rows.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_196_btree_persistent_range_bounds_prune.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Integration test using only public APIs (PersistentBTree::create/open, put, range_with_page_count, range, entries, generation): build a tree with at least 3 levels (e.g. 400 keys of 64-byte values) and assert (1) range_with_page_count(Some(k100), Some(k110)) returns exactly the 11 expected rows in key order and its page count is strictly less than the page count of range_with_page_count(None, None); (2) the same holds for one-sided bounds (Some(k300), None) and (None, Some(k50)); (3) an empty range between two adjacent keys returns zero rows and a page count no greater than the narrow-range count; (4) inverted bounds still return (empty, 0); (5) after reopening the store, results and page counts are unchanged and generation is stable; (6) a BTreeMap<Vec<u8>, Vec<u8>> built from the same puts matches the returned rows for every probed range. Failure cases: a corrupted child pointer or out-of-range separator must still surface as a PersistentError and poison the handle rather than silently returning partial rows.

## Measurement
The new integration test records pages read via range_with_page_count for a full scan and for narrow, one-sided, and empty ranges on the same tree, asserting narrow < full and that row sets equal a BTreeMap reference. No private fields or cfg(test) hooks are used; all observations come from public return values.

Run full offline Rust and Python suites. Record raw evidence and limits.
