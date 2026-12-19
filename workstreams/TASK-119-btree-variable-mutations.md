# TASK-119 — M6 B-tree variable-size mutation recovery

## Goal
Exercise deterministic mixed inserts, replacements and deletes of variable-length binary keys and values across multiple B-tree levels and page splits. Include empty values, repeated keys and absent deletes. Compare get, entries and bounded ranges with an independent BTreeMap after each phase and after repeated reopen. Bound workload and report operation counts. No engine changes.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_119_btree_variable_mutations.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Use an independent BTreeMap oracle where applicable. Run full offline Rust and Python suites. Record actual results and report limitations honestly.
