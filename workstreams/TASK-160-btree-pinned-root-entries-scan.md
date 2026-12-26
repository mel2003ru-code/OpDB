# TASK-160 — M6 Pinned B-tree root full entries scan with page-count accounting

## Goal
PinnedRoot exposes only root() and read_page(id), so a caller holding a snapshot must re-implement the tree walk to read all live entries, and cannot observe how many pages the walk touched. Add a public PinnedRoot::entries_with_page_count(&self) -> Result<(Vec<(Vec<u8>, Vec<u8>)>, usize), ManifestError> that walks the pinned root in key order, returns the live entries, and reports the number of distinct pages read. The walk must reuse the existing generation checks in PinnedRoot::read_page, must not mutate the publisher, and must not change the on-disk format, manifest encoding, or any existing signature.

## Scope
Existing source allowed: rust/opdb-core/src/btree_manifest.rs. Add only rust/opdb-core/tests/task_160_btree_pinned_root_entries_scan.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add PinnedRoot::entries_with_page_count(&self) -> Result<(Vec<(Vec<u8>, Vec<u8>)>, usize), ManifestError> in rust/opdb-core/src/btree_manifest.rs. It returns entries in ascending key order and a page count equal to the number of distinct page ids read during the walk. The result must equal a BTreeMap<Vec<u8>, Vec<u8>> oracle built from the same published state, including after deletes and after a later publish that the pinned snapshot must not observe. A snapshot taken before a publish still returns the older entries and page count. A page whose generation exceeds the pinned manifest generation, or a root page whose generation differs from the pinned generation, must return Err(ManifestError::Malformed) rather than partial entries. An empty tree returns an empty vector and a page count of at least 1. Existing PinnedRoot::root and read_page behavior is unchanged.

## Measurement
A new Rust integration test using only public APIs: create a PersistentBTree, insert enough keys to force multiple pages, snapshot a PinnedRoot, then assert entries_with_page_count equals the BTreeMap oracle and that the returned page count is strictly less than the total page count of the tree for a full scan. After a further publish, assert the old snapshot still returns the old entries and the same page count. Failure cases: a snapshot whose pinned generation is older than a page it reads must yield ManifestError::Malformed, and an empty tree must yield an empty vector with page count >= 1.

Run full offline Rust and Python suites. Record raw evidence and limits.
