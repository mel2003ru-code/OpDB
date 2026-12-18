# TASK-109 — M6 share paths for B-tree batch replacements

## Goal
Implement a bounded copy-on-write path for batches consisting only of replacements of existing keys. Share copied ancestors where possible. Preserve last-write-wins for repeated keys, return counts, atomic publication and fallback for insertions, deletes or page overflow. Test adjacent and distant leaves and repeated keys against BTreeMap after reopen. Compare new page counts.

## Scope
Existing source allowed: rust/opdb-core/src/btree_persistent.rs. Add only rust/opdb-core/tests/task_109_btree_batch_replacements.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap oracle where applicable. Run full offline Rust and Python suites. Record actual results and report limitations honestly.
