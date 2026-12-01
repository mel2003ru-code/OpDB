# TASK-057 — M6 Manifest durability and uncertain publication

Fix audit finding #43 comment 7260040488 before accepting dependent LSM changes. Preserve all old and new data files if manifest publication fails; close the writer and require reopen. Propagate directory sync errors on platforms that support it. On reopen, sync the visible manifest directory before removing obsolete files. Sync new WAL directory entry before accepting writes. Windows directory sync remains explicitly unsupported by this std-only implementation.

Acceptance: ordinary Python and Rust regression, injected errors before and after manifest rename during flush and compaction, old/new files retained on error, rejected subsequent writes, exact literal oracle values after reopen and continued writes. Independent extra check and green CI before merge. This is a bounded fix, not a power-loss durability claim; WAL defects tracked separately.
