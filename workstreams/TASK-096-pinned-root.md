# TASK-096 — pin an immutable published root and its page reader

After TASK-095 DONE, implement a low-level root view within the approved
single-writer fixed-root scope (Issue #43 comment 7391350736). The high-level
persistent tree query API remains a separate future task.

Change only rust/opdb-core/src/btree_manifest.rs and add
rust/opdb-core/tests/task_096_pinned_root.rs. Standard library only, <=600 lines.
On Unix provide RootPublisher::snapshot(&self,index_budget_bytes:usize)
-> Result<PinnedRoot,ManifestError>. A public cloneable Send + Sync PinnedRoot
owns a copied RootManifest, the bounded PageReader from TASK-095 and a shared
std::sync::Arc of the existing manifest OwnedLock. Expose root(&self)->RootManifest
and read_page(&self,id:u64)->Result<DiskPage,ManifestError>. Protect both
ownership guards until the final view drops. Reject failed publishers with
Failed and absent roots with Malformed. Propagate PageReader errors. Reject
pages newer than the pinned generation and mismatched root generations.
Older COW children remain valid. No changes to disk format, lock internals,
publication, cache defaults, recovery, existing tests or writer concurrency.
This primitive freezes the current physical page index; it is not an API
for checking reachability from the root.

Test two deterministic seeds with real single leaf publications. Keep
two generations alive, compare root and page data to a separate BTreeMap,
check budget rejection, no-root rejection and invisibility of later IDs.
Use an injected TempSynced error on a third publication. Verify no new
snapshot on failure, earlier views stay readable, Busy after publisher drop
until all clones drop and successful reopen at the last acknowledged root.
Report checked generations and seeds. Require full Python, ordinary offline
cargo tests, an independent uncommitted probe and green exact-HEAD CI.
Do not claim power loss safety or full query snapshots.
