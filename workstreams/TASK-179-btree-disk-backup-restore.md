# TASK-179 — M6 Persistent B-tree backup/restore and integrity check

## Goal
Add a backup/restore path for Persistent B-tree page files and manifests that restores a consistent database and detects damaged or truncated files; restore must be fail-closed and never replace the target with a partial backup.

## Scope
Existing sources allowed: rust/opdb-core/src/btree_disk.rs, rust/opdb-core/src/btree_manifest.rs, rust/opdb-core/src/btree_persistent.rs. Add only the backup/restore entry points needed for acceptance; use temporary directories. Do not change on-disk format, public storage contracts or existing APIs. Do not modify protected files.

## Acceptance
Taking a snapshot during/after a series of put/delete operations, restoring into a new directory and reopening it, entries() and range scans must match an independent BTreeMap; damaged or truncated pages produce an explicit error rather than silent data loss; repeated backup over the same durable source is idempotent; backup failure returns an explicit error and leaves the original and prior valid backup unchanged.

## Measurement
Perform sequential writes, capture snapshot digest and file lineage, restore to a new directory, compare all entries/ranges with an independent oracle, repeat backup for same durable source, and run the focused test plus the full offline Rust suite; record raw evidence and limits.
