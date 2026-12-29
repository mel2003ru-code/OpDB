# TASK-173 — M6 Persistent B-tree put: single COW walk instead of get then batch

## Goal
PersistentBTree::put currently calls get(key) to learn the previous value and then batch(&[Mutation::Put]) which performs a second full root-to-leaf copy-on-write walk, so every put reads the path twice and allocates the new pages after a redundant lookup. Change put so it returns the previous value from the same single COW walk that installs the new value, keeping the existing return contract (Ok(Some(old)) when the key existed, Ok(None) when it did not) and the existing publication, generation, and failure semantics. Do not change any public signature, on-disk page format, manifest format, or error variants.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_173_btree_persistent_put_single_walk.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
PersistentBTree::put(key, value) keeps its exact signature and returns Ok(Some(previous)) for an existing key and Ok(None) for a new key, with generation() advancing by exactly 1 per successful put and the value readable via get and entries afterwards. A put that fails validation (oversized key or value) returns the existing error and leaves generation(), entries(), and the on-disk manifest unchanged. A put whose publication hook fails leaves the previously committed root readable and the tree poisoned exactly as batch does today. The implementation must not call get() or batch() from put, and must not build a BTreeMap or any other full-tree materialization to find the old value; the old value must come from the leaf page already decoded during the COW walk. Existing batch, delete, range, and recovery behavior must be unchanged.

## Measurement
A new Rust integration test using only public APIs (PersistentBTree::create/open, put, get, entries, generation, batch_with_hook) runs N=2000 puts over a tree of at least 3 levels and asserts: (1) every put returns the correct previous value (None for fresh keys, Some(old) for overwrites); (2) generation() equals 1 + number of successful puts; (3) entries() matches a reference BTreeMap built in the test; (4) a failed put (oversized value) leaves generation() and entries() identical to before the call. The test also records page_cache_stats() page_file_reads before and after a single overwrite put on a warm cache and asserts the read count does not exceed the depth of the tree, demonstrating the redundant pre-write lookup walk is gone.

Run full offline Rust and Python suites. Record raw evidence and limits.
