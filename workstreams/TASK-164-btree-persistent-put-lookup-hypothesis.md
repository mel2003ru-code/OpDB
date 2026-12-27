# TASK-164 — M6 Persistent B-tree put: falsifiable hypothesis on redundant pre-write point lookup

## Goal
Test whether PersistentBTree::put's unconditional get() before batch() is a measurable cost on the persistent B-tree write path. On the base, put(key, value) calls self.get(&key) to return the old value, then batch(&[Mutation::Put(..)]) which re-walks the tree and republishes a root; delete() likewise pre-reads. Hypothesis: for a fresh-key put on a tree of depth >= 2, the pre-read accounts for a bounded, observable share of page reads (page_cache_stats misses and page_file_reads) and of wall time, and a single-descent put that returns the old value without a separate lookup would reduce both. This is a bounded experiment only: no format, public API, or trust-model change.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_164_btree_persistent_put_lookup_hypothesis.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add one Rust integration test using only public APIs (PersistentBTree::create/open, put, get, delete, entries, range_with_page_count, configure_page_cache, page_cache_stats, generation). Build a tree with enough keys to reach depth >= 2 (verify via range_with_page_count page counts), then measure page_cache_stats deltas around a single put of a fresh key and around a put of an existing key, with cache disabled and with a small cache. Assert the observable invariants: put returns the previous value (None for fresh, Some(old) for overwrite); generation increments by exactly 1 per put; entries() and range_with_page_count() reflect the new value; a failed put (oversized record) leaves generation, entries, and page counts unchanged. Record the measured pre-read cost as a BTreeMap<String, u64> keyed by scenario name (fresh-key put, overwrite put, delete) so the hypothesis is falsifiable: if the pre-read adds no measurable page reads or time beyond the single mutation descent, the hypothesis is rejected and the test still passes on the invariants. Failure cases must be covered: unknown key delete returns None and does not bump generation; oversized key/value returns an error with no state change.

## Measurement
From the new integration test, report per-scenario page_cache_stats deltas (hits, misses, page_file_reads) and generation deltas for fresh-key put, overwrite put, and delete on a depth >= 2 tree, plus a coarse wall-clock ratio of put to a single get on the same key. Hypothesis is supported if fresh-key put shows strictly more page reads than one point get on the same tree; rejected if equal. No private fields, no cfg(test) internals, no SQLite comparison.

Run full offline Rust and Python suites. Record raw evidence and limits.
