# TASK-183 — M6 LSM compaction merge: advance each cursor once per key instead of re-peeking every stream

## Goal
In rust/opdb-core/src/lsm/compaction.rs, merge_tables currently re-peeks every cursor three times per emitted key: once to find the minimum key, once scanning newest-to-oldest for the winning value, and once more to drop the key from older streams. Each peek can refill a block, so a merge of N tables over K distinct keys performs about 3*N*K cursor peeks. Change merge_tables to a single-pass k-way merge that peeks each cursor once per key, keeps the current entry per cursor, and advances only the cursors whose key equals the emitted key, preserving newest-table-wins and tombstone semantics. No public API, on-disk format, or trust model changes.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/compaction.rs. Add only rust/opdb-core/tests/task_183_lsm_compaction_cursor_advance_single_pass.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
merge_tables keeps its exact signature and returns the same Vec<(Vec<u8>, Vec<u8>)> as before for all inputs. Add a Rust integration test that builds overlapping SSTables with write_sstable, including duplicate keys across tables, tombstones in newer tables, and keys unique to one table, and asserts merge_tables output equals a BTreeMap-based reference merge (newest table wins, tombstones dropped). Add a failure case: a corrupt SSTable passed to merge_tables still returns Err and does not panic. Add a counting check observable through public APIs: with a small block cache budget, the number of block cache misses reported by SsTable::block_cache_stats after merge_tables must not exceed the number of blocks in the input tables, proving each block is decoded at most once per merge instead of once per peek.

## Measurement
From the integration test, call SsTable::configure_block_cache with a budget smaller than the total table size, record block_cache_stats before and after merge_tables, and assert misses <= total blocks across the input tables. Also assert output equality against the BTreeMap reference for the overlapping, tombstone, and unique-key cases, and assert Err on a corrupted table.

Run full offline Rust and Python suites. Record raw evidence and limits.
