# TASK-197 — M6 B-tree publish: append new pages in one batched write instead of per-page append

## Goal
RootPublisher::publish currently appends each new page through a separate PageStore::append_page call, so a publish of N pages performs N write/sync round trips. Add an internal batched append path used by publish so all new pages of one publication are written in a single sequential pass, while keeping the existing public signatures, manifest format, and failure semantics unchanged. The change must be observable through public APIs: after publish, page_cache_stats, root(), and read_page must behave identically, and a failed publication must still leave the previous committed root readable.

## Scope
Existing source allowed: rust/opdb-core/src/btree_disk.rs, rust/opdb-core/src/btree_manifest.rs. Add only rust/opdb-core/tests/task_197_btree_manifest_publish_append_batch.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add a public method PageStore::append_pages(&mut self, pages: &[DiskPage]) -> Result<(), PageStoreError> that validates every page (duplicate id, unallocated id, encode error) before writing any bytes, then writes all encoded pages in one contiguous write and syncs once; on any validation error nothing is written and the store stays healthy. RootPublisher::publish must use this batched path for its new_pages slice. Acceptance is verified by a new Rust integration test using only public APIs: (1) publish a batch of 8 new pages and assert root() returns the new generation, read_page returns each page, and page_cache_stats is unchanged versus a per-page publish of the same pages; (2) publish with a duplicate page id in new_pages and assert the error is returned, the previous root() is still readable, and a subsequent valid publish succeeds; (3) publish with an unallocated page id and assert the same fail-closed behavior; (4) reopen the store and assert all pages from the successful publish are present. The test must not inspect private fields or cfg(test) internals. Compare results against an independent BTreeMap oracle.

## Measurement
In the new integration test, count write syscalls indirectly by timing and by asserting the batched path: publish 8 pages via publish and record elapsed time and that a single append_pages call is used (observable via a public counter-free check: the test asserts append_pages succeeds for the same slice and that publish of the same slice yields identical root and page contents). Also assert that a publish containing an invalid page id returns an error and leaves root() equal to the pre-publish manifest, and that reopening the page store after a successful batched publish reads back all 8 pages.

Run full offline Rust and Python suites. Record raw evidence and limits.
