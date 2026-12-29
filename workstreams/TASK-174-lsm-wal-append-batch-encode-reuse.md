# TASK-174 — M6 LSM WAL append_batch: falsifiable hypothesis on per-batch record re-encoding

## Goal
Test whether WalWriter::append_batch re-encodes the whole batch record on every call in a way that dominates append cost for small batches. Hypothesis: for batches of 1-8 ops, the encode_record work inside append_batch is a measurable fraction of total write_batch time, and a single pre-encoded buffer reused across repeated identical batches would reduce per-batch cost by at least 10%. The experiment is bounded to a fixed op count and fixed payload sizes, uses only public Db and WalWriter APIs, and must be falsifiable: if the measured encode share is below the threshold or the reuse variant shows no gain, the hypothesis is rejected and no production change is proposed.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_174_lsm_wal_append_batch_encode_reuse.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add a Rust integration test that, through public APIs only (Db::open, Db::write_batch, WalWriter::create/append_batch/bytes_written, read_wal), runs a bounded experiment: N=2000 batches of 1, 4, and 8 Put ops with fixed 32-byte keys and 64-byte values under SyncPolicy::Never, recording elapsed time and WalWriter::bytes_written. The test must also build a control path that encodes the same batch once and appends the pre-encoded bytes repeatedly, and assert the control is not slower than the per-call path by more than a fixed tolerance. Failure cases must be covered: an empty ops slice must not change bytes_written; a batch containing an oversized key or value must return an error and leave bytes_written unchanged; a closed writer must return Error::Closed. The test must report the measured encode share and fail if the hypothesis threshold is not met, so the result is falsifiable rather than a pass-through. No BTreeMap-based merge or scan behavior is touched by this task.

## Measurement
From the new integration test, record per-batch wall time and WalWriter::bytes_written for batch sizes 1, 4, and 8, plus the control pre-encoded path. Compute encode share as (per-call time minus control time) divided by per-call time. Hypothesis is supported only if encode share is at least 10% for at least one batch size and the control path is not slower beyond tolerance; otherwise the hypothesis is rejected. All numbers come from public API calls in the test, with no private fields or cfg(test) internals.

Run full offline Rust and Python suites. Record raw evidence and limits.
