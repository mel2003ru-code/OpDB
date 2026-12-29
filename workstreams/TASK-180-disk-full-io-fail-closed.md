# TASK-180 — M6 fail-closed behavior under disk-full/I-O error

## Goal
Verify and harden fail-closed behavior for LSM and Persistent B-tree when append, sync or publication fails due to disk-full or controlled I/O error: the database may not acknowledge or expose a later write after a failed boundary, and recovery must return a coherent prefix or an explicit error with recovery files preserved.

## Scope
Existing sources allowed: rust/opdb-core/src/lsm/wal.rs, rust/opdb-core/src/lsm/manifest.rs, rust/opdb-core/src/lsm/db.rs, rust/opdb-core/src/btree_disk.rs, rust/opdb-core/src/btree_manifest.rs, rust/opdb-core/src/btree_persistent.rs. Add only controlled fault-injection hooks and tests; do not modify on-disk format or protected files. Use temporary directories; avoid filling the real host disk.

## Acceptance
Each injected write/sync/publish failure leaves the durable state either unchanged and coherent, or returns an explicit error that is not treated as success; reopen shows the coherent prefix or refuses to open with a preservation of recovery files; the previous valid state is never replaced by a half-written state.

## Measurement
Control a failing writer/sync/publish boundary for both LSM and B-tree, then re-open and compare entries with an independent oracle; repeat and record raw evidence and limits for normal success and failure paths.
