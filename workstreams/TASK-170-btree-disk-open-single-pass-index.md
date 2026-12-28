# TASK-170 — M6 B-tree page store open: build offsets and allocation state in one pass

## Goal
PageStore::open currently seeks and reads each 4096-byte page individually, decodes it, and inserts into a HashMap while tracking max_id. Replace this with a single sequential buffered read of the whole page file (chunked to avoid unbounded memory), decoding each page in order and building the offset index and next_id in one pass, preserving every existing error (TruncatedTail, DuplicatePageId, decode errors) and the exact same public API and on-disk format.

## Scope
Existing source allowed: rust/opdb-core/src/btree_disk.rs. Add only rust/opdb-core/tests/task_170_btree_disk_open_single_pass_index.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
No public signature, error variant, or disk format changes. PageStore::open must still return PageStoreError::TruncatedTail for a file whose length is not a multiple of PAGE_SIZE, PageStoreError::DuplicatePageId for a file containing two pages with the same id, and the decode error for any corrupt page, and must still set next_id to max_id+1 (or None on overflow) and leave offsets identical to the previous implementation. A new Rust integration test using only public APIs (PageStore::create, allocate_page_id, append_page, sync, drop, PageStore::open, read_page, allocate_page_id) must: (1) create a store with N=512 pages, reopen it, and assert every page reads back byte-identical and that the next allocated id equals N+1; (2) assert a truncated copy of that file fails with TruncatedTail; (3) assert a copy with one page's id field rewritten to duplicate an earlier id fails with DuplicatePageId; (4) assert a copy with a flipped byte inside a page body fails with the checksum error. Compare results against an independent BTreeMap oracle.

## Measurement
In the same integration test, time PageStore::open on the 512-page (2 MiB) store over 20 iterations before and after the change and record median wall-clock nanoseconds; the change is accepted only if the median open time drops by at least 25% and all four correctness assertions above pass. Report the measured medians in the task notes.

Run full offline Rust and Python suites. Record raw evidence and limits.
