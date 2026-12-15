# TASK-095 — immutable readers sharing a PageStore lifetime

After TASK-094 DONE, combine frozen indexes and positional reads under the
single-writer snapshot scope approved in Issue #43 comment 7391350736.
No logical snapshot queries at this stage.

Change only rust/opdb-core/src/btree_disk.rs and add
rust/opdb-core/tests/task_095_reader.rs. Standard library only, <=600 lines.
On Unix provide PageStore::reader_snapshot(&self,index_budget_bytes:usize)
-> Result<PageReader, PageStoreError>. PageReader must be public, cloneable,
Send + Sync and provide index_bytes(&self)->usize and
read_page(&self,id:u64)->Result<DiskPage,PageStoreError>.
Use the existing FrozenPageIndex for a bounded snapshot and the existing
read_verified_at helper for every read. Unknown/new IDs are rejected.
Hold the original OwnedLock through std::sync::Arc, sharing across writer and
views. Preserve the OwnedLock implementation and its explicit unlock semantics.
Existing cursor operations may borrow a shared &File, without changing
offsets, seek order, error handling, cache behavior or sync boundaries.
No lock reacquisition, new cache, page copies for snapshot storage, format
changes, new dependencies, unsafe code, page reuse or concurrent writers.

Test on real files against an independent BTreeMap built from original pages.
Use two deterministic seeds; four scoped threads must read cloned views
while the writer appends and syncs. Check every answer, old/new visibility,
budget rejection, writer drop and Busy until the last clone drops, then
reopen. Check errors on a corrupted page even after a warm read. Preserve
ordinary parallel ownership regressions. Report seeds and checked reads.
Require full Python, ordinary cargo test --offline, an uncommitted independent
probe and green exact-HEAD CI. No performance or logical isolation claim.
