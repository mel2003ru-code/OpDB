# TASK-172 — M6 Persistent B-tree batch: validate record sizes once per batch instead of per op

## Goal
In PersistentBTree::batch_with_hook (rust/opdb-core/src/btree_persistent.rs) every incoming Mutation is validated by constructing a synthetic one-entry DiskPage and calling btree_disk::encode on it, so a batch of N ops performs N full 4096-byte page encodes before any durable byte is touched. Replace that per-op encode with a single bounded size check that preserves the exact same rejection rule (a key/value that cannot fit a page yields PersistentError::RecordTooLarge) and the same all-or-nothing validation order, without changing the public API, the on-disk page format, or the trust model.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_172_btree_persistent_batch_validate_once.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add an integration test using only public APIs (PersistentBTree::create/open, batch, batch_with_hook, get, entries, generation, page_cache_stats). Assert: (1) a batch containing one oversized Put (key or value larger than a page can hold) returns Err(PersistentError::RecordTooLarge) and leaves generation(), entries() and the reopened store unchanged, including when the oversized op is not first; (2) a batch mixing valid Puts, Deletes and duplicate keys still commits with the same row count and final entries as before the change; (3) an empty batch still returns the committed length and writes nothing; (4) after the change, a batch of many small ops performs no per-op page encode, observable as unchanged committed generation and identical entries while the batch call succeeds. Keep the existing BTreeMap-based entry ordering and error variants untouched.

## Measurement
From the new integration test, time PersistentBTree::batch on a fixed batch of 2000 small Put ops (fresh store, SyncPolicy-free path) before and after the change and record the ratio; also assert the oversized-record rejection path returns RecordTooLarge with zero generation advance. Success criterion: batch wall time drops measurably (target >= 2x on the 2000-op batch) with all acceptance assertions passing and no change to committed entries or error variants.

Run full offline Rust and Python suites. Record raw evidence and limits.
