# TASK-181 — M6 B-tree manifest open: build offsets and allocation state in one pass

## Goal
RootPublisher::open_with_row_count currently opens the page file through PageStore::open, which reads and decodes every page once to build offsets, and then runs verify_reachable_with_rows, which reads and decodes every reachable page a second time. Add a single-pass open path inside btree_manifest.rs that decodes each page exactly once, records its offset and id while validating reachability, generation, separators and row counts, and returns the same (RootPublisher, usize) result. Keep the on-disk format, manifest encoding, public signatures, error variants and trust model unchanged; any page that fails validation must still fail open with the same ManifestError.

## Scope
Existing source allowed: rust/opdb-core/src/btree_manifest.rs. Add only rust/opdb-core/tests/task_181_btree_manifest_open_single_pass.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add an integration test in rust/opdb-core/tests that creates a PersistentBTree, inserts enough keys to build a multi-level tree (at least 3 levels, >200 keys), reopens it, and asserts entries() and generation() match the pre-close state. Instrument the single-pass open with a public counter or observable (e.g. a new pub fn open_page_reads() -> usize on RootPublisher, or a returned stat) and assert the reopen decodes each stored page exactly once: reads == page count, not 2x. Failure cases: (1) truncate the page file by one byte and assert open returns ManifestError::Pages(PageStoreError::TruncatedTail); (2) corrupt a reachable page's CRC and assert open returns a ManifestError::Pages decode error; (3) corrupt the manifest CRC and assert ManifestError::Checksum; (4) a page whose generation exceeds the manifest generation must still be rejected with ManifestError::InvalidGraph. Existing tests for open_with_row_count row counts and BTreeMap-based cache_config must keep passing unchanged.

## Measurement
In the new integration test, record the number of page decodes during RootPublisher::open_with_row_count on a tree with N stored pages. Baseline (current code) decodes 2N pages (PageStore::open pass plus verify_reachable pass); the task is complete when the count is N and the reopened tree returns identical entries and generation. Also assert wall-clock reopen time on a 2000-key tree does not regress and that all four failure cases return the same error variants as before.

Run full offline Rust and Python suites. Record raw evidence and limits.
