# TASK-198 — M6 Pinned B-tree root range scan: report pages read per range

## Goal
PinnedRoot exposes range_with_page_count but no way to observe how many pages a range scan actually reads, so callers cannot tell whether a pinned snapshot scan is touching only the pages inside the requested bounds. Add a public page-count-reporting range scan on PinnedRoot that returns the rows plus the number of pages read, without changing the existing range_with_page_count signature, the on-disk format, or the trust model.

## Scope
Existing source allowed: rust/opdb-core/src/btree_manifest.rs. Add only rust/opdb-core/tests/task_198_btree_manifest_pinned_root_range_page_count.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add a public method on PinnedRoot in rust/opdb-core/src/btree_manifest.rs, e.g. pub fn range_with_page_count(&mut self, lower: Option<&[u8]>, upper: Option<&[u8]>) -> Result<(Vec<(Vec<u8>, Vec<u8>)>, usize), ManifestError> (or a distinctly named sibling if that name is taken), returning the same rows as the existing range scan plus the count of pages read from the pinned snapshot. The count must be observable through public APIs only. A new Rust integration test must assert: (1) an empty range (inverted bounds or bounds outside all keys) returns zero rows and zero pages read; (2) a full-range scan returns all rows and a page count equal to the number of pages reachable from the pinned root; (3) a narrow range whose bounds fall inside one leaf returns a page count strictly smaller than the full-range count; (4) results and counts are identical before and after a subsequent publish on the parent publisher, proving the pinned snapshot is unaffected; (5) a BTreeMap built from the returned rows equals the expected key/value map. Failure cases: inverted bounds must not error and must not read pages; a corrupted or unreachable page must surface as ManifestError rather than a panic.

## Measurement
The integration test records the returned page count for full-range, narrow-range, and empty-range scans on a pinned root over a tree with at least two levels, and asserts narrow < full and empty == 0. It also compares the full-range count against the page count obtained from the same pinned root's existing page-count-reporting scan, and re-runs the narrow scan after the parent publisher publishes a new root to confirm the count is unchanged.

Run full offline Rust and Python suites. Record raw evidence and limits.
