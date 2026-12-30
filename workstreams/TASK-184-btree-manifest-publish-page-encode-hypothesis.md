# TASK-184 — M6 B-tree publish: falsifiable hypothesis on per-page re-encode cost in publish

## Goal
Test a falsifiable hypothesis about RootPublisher::publish: the excerpt shows publish validates each new page by re-encoding it (encode(&page) per page) before writing, so publish cost should scale with new_pages.len() times full 4096-byte page encoding. Hypothesis: for a fixed total payload, publish wall time grows linearly with the number of new pages and the per-page encode dominates over the single manifest write. Measure publish latency through the public RootPublisher::publish API for page counts 1, 8, 64, 256 with equal total bytes, and compare against a control that publishes the same pages in one call vs repeated single-page calls. Falsify if per-page cost is not observable or if manifest I/O dominates.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_184_btree_manifest_publish_page_encode_hypothesis.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add a Rust integration test using only public APIs: RootPublisher::create, allocate_page_id, publish, root, read_page, and PinnedRoot::read_page. Build DiskPage values with BTreeMap-free fixed entries of equal size, publish N pages in one call for N in {1,8,64,256}, record elapsed time per publish, and assert the committed root generation and root_id advance and every page is readable with identical entries. Also publish the same N pages one at a time and assert the final root matches the batched result. Failure cases: publishing a page whose id was not allocated must return an error and leave root() unchanged; publishing a duplicate page id must error; a page with generation newer than the new root must be rejected. Assert no partial publication is visible after any error.

## Measurement
From the integration test, report median publish duration for N=1,8,64,256 batched publishes and for N single-page publishes, plus the ratio of per-page time at N=256 vs N=1. Hypothesis is supported if batched publish time grows roughly linearly with N and per-page cost at N=256 is within 2x of N=1; falsified if time is flat or dominated by a constant manifest write. All numbers come from public publish calls and std::time::Instant.

Run full offline Rust and Python suites. Record raw evidence and limits.
