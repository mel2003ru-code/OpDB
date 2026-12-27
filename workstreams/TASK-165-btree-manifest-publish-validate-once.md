# TASK-165 — M6 B-tree publish: validate new pages once instead of re-encoding each page

## Goal
RootPublisher::publish_with_hook currently validates every new page by calling btree_disk::encode(p) for each page, then PageStore::append_page calls encode again for the same page, so each published page is serialized twice. Change publish_with_hook to encode each new page exactly once and reuse those bytes for the append, keeping the same validation order, error variants (ManifestError::Malformed for invalid pages, ManifestError::Pages for storage errors), commit boundaries, and on-disk format. No public API, format, or trust-model change.

## Scope
Existing source allowed: rust/opdb-core/src/btree_manifest.rs. Add only rust/opdb-core/tests/task_165_btree_manifest_publish_validate_once.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add a Rust integration test using only public APIs (RootPublisher::create, allocate_page_id, publish_with_hook, open, root, read_page). Build a batch of N new pages (e.g. 64 leaf pages plus a root) and publish them; assert publish returns a RootManifest with generation 1 and root_id equal to the root page, that reopen via RootPublisher::open succeeds, and that read_page returns each page with identical entries and generation. Assert the failure cases: a batch containing a page whose id is not allocated, a duplicate page id, a page with generation != next_generation, and a page too large to encode all still return ManifestError::Malformed and leave root() unchanged; a hook returning an io::Error at CommitBoundary::PagesWritten still yields ManifestError and leaves the publisher failed. Confirm the BTreeMap of page id to encoded bytes is built once per publish and that no page is encoded more than once (observable via a counting wrapper only if it stays public; otherwise assert behavior equivalence and document the single-encode path in the test comment).

## Measurement
In the integration test, publish a batch of 64 pages of ~1 KiB entries and record wall time for 200 publish cycles before and after the change on the same machine; report median and p95. Expected: no regression and a measurable reduction in per-publish time proportional to page count, since encode work halves. Also assert the observable invariants above (generation, root_id, reopen, read_page equality, Malformed on invalid batches, failed state after hook error) so the optimization is falsifiable.

Run full offline Rust and Python suites. Record raw evidence and limits.
