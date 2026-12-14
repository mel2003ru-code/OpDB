# TASK-094 — cursor-independent verified page reads

After TASK-093 DONE, implement the positional read primitive for the
single-writer snapshot scope approved in Issue #43 comment 7391350736.
This stage still borrows the live store. No independent writer or root API.

Change only rust/opdb-core/src/btree_disk.rs and add
rust/opdb-core/tests/task_094_positional.rs. Standard library only, <=600 lines.
On Unix add PageStore::read_page_at(&self,id:u64)->Result<DiskPage,PageStoreError>.
Use the store's own ID map, ensure_healthy and a private read_verified_at
helper receiving &File, offset and expected ID for later pinned readers.
Use std::os::unix::fs::FileExt::read_exact_at into one PAGE_SIZE buffer,
decode every time and reject a mismatched ID. Missing IDs, truncation,
corruption and failed stores must return errors. No seek, cursor sharing,
cache reads or writes, lock changes, on-disk changes or changes to existing
methods. No new dependencies or unsafe code.

Test real files with out-of-order appends, two fixed seeds and an independent
BTreeMap of expected pages. Exercise parallel scoped reads from one shared
borrow, missing IDs, reopen and normal writer reads/appends after readers
finish. Check that the ordinary cache statistics are unchanged by positional
reads. Use isolated temporary files to test flipped bytes, valid pages at the
wrong offset and truncation. No timing claims. Report seeds and checked reads.
Require full Python, ordinary offline cargo tests, a separate uncommitted
probe and green exact-HEAD CI.
