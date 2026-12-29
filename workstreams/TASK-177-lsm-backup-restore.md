# TASK-177 — M6 LSM backup/restore durable snapshot

## Goal
Add a public LSM backup path that creates a self-contained durable copy of an LSM directory and restores it into a new directory. Backup must capture MANIFEST, live SSTables and live WAL segments, then verify the copy before it is considered valid. Operators must never observe a silent partial backup as a clean backup.

## Scope
Existing sources allowed: rust/opdb-core/src/lsm/manifest.rs, rust/opdb-core/src/lsm/wal.rs, rust/opdb-core/src/lsm/sstable.rs, rust/opdb-core/src/lsm/db.rs. Add only the public backup/restore entry points needed to support the acceptance and a focused integration test under rust/opdb-core/tests/. Do not change the on-disk format, public storage contracts, or existing semantics. Do not modify protected files. Use Rust std and temporary directories.

## Acceptance
A successful backup of an active LSM produces a directory containing MANIFEST, all live SSTables and all live WAL segments, with no stale/orphan files copied as part of the accepted snapshot. After further writes, Db::open restores the snapshot in a new directory and every key/value matches an independent BTreeMap oracle. A second backup taken after the first is deterministic/idempotent for the same durable source state. Any I/O failure during backup returns an explicit error and leaves the original directory and the previous valid backup state unchanged; a failed restore does not replace the target directory with a half-written backup. A repeated backup with no durable source change reports the same snapshot digest/content.

## Measurement
Write 1000 unique keys plus a second batch in one database directory, capture backup digest and source MANIFEST lineage, restore into a new directory, compare all entries with a BTreeMap oracle, and count/verify copied files. Repeat the backup over the same durable source and compare digests. Record failure-case behavior with a controlled copy-time error.

Run the focused integration test and the full offline Rust suite; record raw evidence and limits.
