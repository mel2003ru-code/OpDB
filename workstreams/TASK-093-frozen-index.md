# TASK-093 — bounded immutable PageStore offset index

After TASK-092 DONE, implement the first component for the single-writer
read-only snapshots approved in Issue #43 comment 7391350736. A frozen
index describes appended pages, not logical commit visibility.

Change only rust/opdb-core/src/btree_disk.rs and add
rust/opdb-core/tests/task_093_index.rs. Standard library only, <=600 lines.
Add public cloneable FrozenPageIndex and PageStore::frozen_index(&self,
budget_bytes: usize) -> Result<FrozenPageIndex, PageStoreError>.
Expose offset(&self,id:u64)->Option<u64> and index_bytes(&self)->usize on
FrozenPageIndex. Include only appended IDs and their actual byte offsets.
Use an Arc shared sorted Vec of (u64,u64) pairs with binary search. No map
clone or page copies. Later appends must not change previously frozen views.
Call ensure_healthy. Reject budgets over 64 MiB, insufficient budgets,
overflow or allocation failure using PageStoreError::Io. Check length times
pair size before try_reserve_exact, and actual capacity times pair size
after it. index_bytes reports that actual allocation only, excluding Arc,
allocator overhead and writer memory. Do not change file format, ownership,
existing APIs, cache, durability or dependencies.

Integration tests on real files must check empty index, exact and insufficient
budgets, oversized budget, unappended and missing IDs, out-of-order appends,
old clones after growth, sync and reopen. Compare every offset to an independent
BTreeMap derived from append order for at least two deterministic seeds.
Verify rejection leaves file and ID allocation intact. No throughput claim.
Report seeds and checked page counts. Require full Python, ordinary offline
cargo tests, a separate uncommitted probe and green exact-HEAD CI.
