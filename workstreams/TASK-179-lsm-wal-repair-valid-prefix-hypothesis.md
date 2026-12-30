# TASK-179 — M6 LSM WAL repair: falsifiable hypothesis on re-decoding the whole segment

## Goal
Test whether repair_wal re-decodes the entire WAL segment to locate the valid prefix before truncating, and whether a single forward scan that stops at the first invalid record yields the same repaired file with less work. The experiment is bounded to one WAL segment written through WalWriter::append_batch, then damaged by appending a torn record tail, and measured through public APIs only (read_wal, repair_wal, WalWriter::open_append, bytes_written).

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_179_lsm_wal_repair_valid_prefix_hypothesis.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add one Rust integration test that: (1) creates a WAL with WalWriter::create, appends N batches via append_batch, records bytes_written, closes it; (2) appends a truncated record tail to the file so read_wal reports a torn tail; (3) calls repair_wal and asserts the repaired file length equals the recorded valid prefix and that read_wal now returns exactly the N batches with no torn tail; (4) asserts WalWriter::open_append succeeds after repair and that a subsequent append_batch is readable; (5) asserts failure cases: repair_wal on a file with a corrupt header returns an error and leaves the file bytes unchanged, and repair_wal on an already-valid file is a no-op that preserves bytes. The test must not use private fields or cfg(test) internals; it may use a BTreeMap to compare decoded batch contents against expected key/value pairs.

## Measurement
Observable from the integration test through public APIs: repaired file length equals the pre-damage bytes_written value, read_wal batch count and BTreeMap contents match the N appended batches, and a post-repair append_batch is visible after reopening. The hypothesis is falsified if repair_wal already performs a single forward scan that stops at the first invalid record, or if the repaired length differs from the recorded valid prefix.

Run full offline Rust and Python suites. Record raw evidence and limits.
