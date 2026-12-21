# TASK-131 — M6 B-tree single-leaf batch replacements

## Goal
Split the blocked TASK-130 into a bounded first step. Optimize consecutive Put operations for existing keys that all resolve to one leaf. Copy that leaf and its ancestors once and publish once. Keep inserts, internal-node keys, multiple leaves, deletes, mixed batches and unencodable final leaves on the existing full rebuild path. Reuse existing validation and publication behavior. No public API, disk format or durability changes. Do not reuse rejected code.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_131_btree_single_leaf_batch_replacements.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap<Vec<u8>, Vec<u8>> oracle after each batch, comparing entries(), get() and range(). Cover a root leaf and a verified leaf in a tree of depth at least three; include multiple distinct existing keys and repeated keys with last value winning. Verify fallback for internal keys, different leaves, absent keys, deletes and mixed ops. Check invalid values leave generation and file length unchanged, and reopen after success. Inject publication failures and verify poisoning and recovered state at the actual boundary. Measure pages appended by batch versus equivalent individual put() calls, using file lengths and the real page size. A single-leaf batch must append at most depth plus one pages and fewer than individual puts. Leaves hold at most eight records, so use at most eight distinct keys per leaf.

## Measurement
Report raw page counts and oracle cases for both a root leaf and a deeper tree. Verify the selected keys actually share a leaf using a unit test with access to private traversal if needed. No throughput claim from page counts. Run full offline Rust and Python suites.

Run full offline Rust and Python suites. Record raw evidence and limits.
