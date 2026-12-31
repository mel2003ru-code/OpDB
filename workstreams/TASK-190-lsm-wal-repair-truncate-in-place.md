# TASK-190 — M6 LSM WAL repair: truncate the torn tail in place instead of rewriting the whole segment

## Goal
repair_wal currently reads the entire WAL segment, decodes it, and rewrites the valid prefix to a temporary file before renaming it over the original, so repairing a torn tail costs a full-segment read plus a full-segment write regardless of how few bytes are torn. Change repair_wal to compute the valid prefix length from the existing decode pass and then truncate the file in place to that length (plus a sync), avoiding the rewrite and rename. Keep the public signature and error behavior unchanged: a segment with a bad magic, unsupported version, or corruption before the torn tail must still fail closed and leave the file untouched; a segment with no torn tail must be a no-op that does not modify the file.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/wal.rs. Add only rust/opdb-core/tests/task_190_lsm_wal_repair_truncate_in_place.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Integration test through public APIs only (Db::open, Db::torn_tail, Db::repair, Db::put, Db::get, Db::close, and std::fs metadata on the WAL file in the database directory). (1) Create a Db, write several batches, close it, append a partial record to the newest WAL segment, reopen: torn_tail() is Some, repair() returns Ok, torn_tail() becomes None, and all previously committed keys are still readable via get. (2) After repair the WAL file length equals the valid prefix length recorded before the torn bytes were appended, and the file's inode is unchanged across repair (metadata ino on unix), proving in-place truncation rather than rewrite-and-rename. (3) A WAL segment whose header magic is corrupted still makes open fail closed and repair_wal return an error, with the file bytes unchanged. (4) A WAL with a corrupt record before the torn tail still fails closed and leaves the file unchanged. (5) A healthy WAL with no torn tail: repair() is a no-op and the file length and inode are unchanged. (6) After repair, new writes succeed and survive a reopen. Compare results against an independent BTreeMap oracle.

## Measurement
In the integration test, record the WAL file length and inode before and after repair() on a segment with a small torn tail (for example 5 bytes) appended to a segment of at least 64 KiB of committed batches. Assert the length shrinks by exactly the torn byte count, the inode is identical, and the repair completes without creating a leftover temporary file in the database directory. Also assert the fail-closed cases leave length, inode, and bytes identical.

Run full offline Rust and Python suites. Record raw evidence and limits.
