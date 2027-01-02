# TASK-200 — M6 LSM WAL append_batch: reuse one record buffer across batches instead of reallocating per batch

## Goal
WalWriter::append_batch currently calls encode_record(ops) on every call, allocating a fresh Vec for the framed record each time. Add a reusable scratch buffer owned by WalWriter so repeated append_batch calls encode into the same allocation, keeping the on-disk WAL bytes and all public signatures unchanged. The improvement must be observable through public APIs only: WalWriter::create/open_append/append_batch/bytes_written/close and read_wal.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/wal.rs. Add only rust/opdb-core/tests/task_200_lsm_wal_append_batch_encode_buffer_reuse.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add a private scratch buffer field to WalWriter and an internal encode_record_into(ops, &mut Vec<u8>) that clears and refills the buffer; append_batch uses it and writes the same bytes as before. Public API, WAL_MAGIC, WAL_VERSION, record framing, CRC, and SyncPolicy behavior stay identical. Integration test: create a WalWriter with SyncPolicy::Never, append 200 batches of 8 ops each, assert bytes_written() equals the sum of record lengths and that read_wal returns exactly the 200 batches in order with identical keys/values; also assert a batch containing a BTreeMap-derived duplicate key sequence (Put then Delete on the same key) replays in order. Failure cases: append_batch after close returns Error::Closed and leaves bytes_written unchanged; a batch whose encoded record exceeds the u32 length limit still returns an error without advancing bytes_written; a torn tail written by truncating the file still yields a torn_tail from read_wal and open_append returns TailNotRepaired.

## Measurement
In the new integration test, record bytes_written() after each of 200 append_batch calls and assert the total equals the exact sum of per-batch encoded record lengths (header + ops), proving no extra bytes or re-framing; assert read_wal(path) returns 200 batches with identical contents. Optionally time 2000 append_batch calls with SyncPolicy::Never and assert the run completes within a generous bound, showing buffer reuse does not regress throughput.

Run full offline Rust and Python suites. Record raw evidence and limits.
