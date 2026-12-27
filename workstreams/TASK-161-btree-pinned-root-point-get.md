# TASK-161 — M6 Pinned B-tree root point lookup with page-count accounting

## Goal
PinnedRoot exposes only read_page and root, so a reader holding a snapshot cannot resolve a key without re-implementing tree descent and counting pages itself. Add a public point lookup on PinnedRoot that descends the pinned root, returns the value for a key, and reports how many pages were read, so snapshot reads are measurable through public APIs without touching the published root or the page cache.

## Scope
Existing source allowed: rust/opdb-core/src/btree_manifest.rs. Add only rust/opdb-core/tests/task_161_btree_pinned_root_point_get.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add `pub fn get_with_page_count(&self, key: &[u8]) -> Result<(Option<Vec<u8>>, usize), ManifestError>` on PinnedRoot in rust/opdb-core/src/btree_manifest.rs. It must descend from self.manifest.root_id using self.read_page, binary-search each page's entries, follow children[i] on a miss, and return the value plus the number of pages read. A missing key returns (None, depth) with no error; an empty tree returns (None, 1). It must not mutate the publisher, must not change the committed manifest, and must keep the existing generation checks (a page newer than the pinned generation is still Malformed). An integration test must build a multi-level tree through PersistentBTree, snapshot it, publish further mutations, and assert the pinned lookup still returns the old value with a page count equal to the descent depth, while a BTreeMap oracle over the snapshot's entries agrees for present and absent keys.

## Measurement
The new integration test observes only public APIs: it records the page count returned by get_with_page_count for present keys, absent keys, and the root-only tree, and asserts the count equals the number of levels descended (1 for a single leaf, 2+ for a split tree). It also asserts the pinned value is unchanged after later publishes and that the BTreeMap oracle matches every probed key, so a regression in descent or generation checking fails the test rather than passing silently.

Run full offline Rust and Python suites. Record raw evidence and limits.
