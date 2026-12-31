# TASK-191 — M6 Pinned B-tree root: full entries scan with page-count accounting

## Goal
PinnedRoot exposes root(), read_page(), range_with_page_count() and snapshot(), but no way to enumerate every live entry of a pinned root with page accounting. Add PinnedRoot::entries_with_page_count(&mut self) -> Result<(Vec<(Vec<u8>, Vec<u8>)>, usize), ManifestError> that walks the pinned root graph once, returns entries in key order, and reports pages read. Keep the existing disk format, manifest encoding, public API of other types, and trust model unchanged; the new method must reuse the same reachability and ordering rules as range_with_page_count.

## Scope
Existing source allowed: rust/opdb-core/src/btree_manifest.rs. Add only rust/opdb-core/tests/task_191_btree_manifest_pinned_root_entries.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add pub fn entries_with_page_count(&mut self) -> Result<(Vec<(Vec<u8>, Vec<u8>)>, usize), ManifestError> on PinnedRoot in rust/opdb-core/src/btree_manifest.rs. Integration test via public API: build a PersistentBTree with enough keys to span multiple pages, publish, take snapshot(0), then assert entries_with_page_count() returns exactly the same ordered (key, value) pairs as PersistentBTree::entries() and that the returned page count is >= 1 and <= the number of pages reachable from the pinned root. Failure cases: (1) a pinned root whose page file is truncated or a page checksum is corrupted must return Err(ManifestError::...) rather than partial entries; (2) an empty tree (root leaf with no entries) must return (vec![], 1) with no error; (3) after a later publish, the pinned snapshot must still return the older entry set and page count, proving the walk uses the pinned root id and not the latest manifest. No change to RootManifest encoding, PAGE_SIZE, or existing signatures. Compare results against an independent BTreeMap oracle.

## Measurement
The new integration test observes only public APIs: it compares PinnedRoot::entries_with_page_count() output against PersistentBTree::entries() for equality of ordered key/value pairs, asserts the reported page count is a positive integer not exceeding the reachable page count, and asserts the three failure cases return the documented results. No private fields, cfg(test) hooks, or timing thresholds are required.

Run full offline Rust and Python suites. Record raw evidence and limits.
