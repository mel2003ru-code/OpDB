# TASK-157 — M6 Pinned B-tree root range scan with page-count accounting

## Goal
PinnedRoot exposes only root() and read_page(id); there is no way to scan a key range against a pinned snapshot, so callers must re-walk the tree by hand and cannot observe how many pages a pinned range read touches. Add a public PinnedRoot::range_with_page_count(lower: Option<&[u8]>, upper: Option<&[u8]>) -> Result<(Vec<(Vec<u8>, Vec<u8>)>, usize), ManifestError> that walks the pinned root using only PinnedRoot::read_page, returns entries in ascending key order with lower <= key < upper, and reports the number of pages read. It must reuse the existing generation and root checks in PinnedRoot::read_page, return an empty result with zero pages when lower > upper, and never mutate the publisher or the page file.

## Scope
Existing source allowed: rust/opdb-core/src/btree_manifest.rs. Add only rust/opdb-core/tests/task_157_btree_pinned_range_page_count.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add PinnedRoot::range_with_page_count with the exact signature above in rust/opdb-core/src/btree_manifest.rs. Integration test through public APIs only: create a PersistentBTree, insert enough keys to build a multi-level tree, publish, take PinnedRoot::snapshot, then assert (a) range_with_page_count(None, None) equals entries() in order; (b) bounded ranges return exactly the keys in [lower, upper) and exclude the upper bound; (c) lower > upper returns (vec![], 0); (d) the page count is >= 1 for a non-empty range and <= the count for the full range; (e) after a later publish the pinned root still returns the old snapshot's rows and page count; (f) a pinned root whose page file is truncated or whose page id is unknown returns Err(ManifestError::Pages(..)) rather than panicking. Do not change encode_manifest, decode_manifest, RootManifest, or any on-disk format; no BTreeMap is required in the implementation, and the result must be a Vec in key order.

## Measurement
The new integration test records the returned page count for a full pinned scan and for a narrow pinned range over a tree of at least 200 keys, and asserts narrow_count <= full_count and narrow_count >= 1. It also asserts the pinned snapshot's rows are unchanged after a subsequent publish, and that a truncated page file yields an Err. All values come from public PinnedRoot and PersistentBTree APIs.

Run full offline Rust and Python suites. Record raw evidence and limits.
