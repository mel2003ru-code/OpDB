# TASK-199 — M6 LSM WAL append_batch: falsifiable hypothesis on per-batch write syscall count

## Goal
Test whether WalWriter::append_batch pays avoidable per-batch write overhead. The excerpt shows append_batch encodes one record then calls file.write_all(&rec) once per batch, so the hypothesis is that batching N small ops into one record already amortizes syscalls and that a single write_all per batch is near-optimal; the falsifiable claim is that measured bytes_written() and wall time scale linearly with batch count, not with op count, and that no extra per-op write or sync occurs. The experiment must also confirm the failure boundary: a partial write leaves the writer closed (subsequent append_batch returns Error::Closed) and a torn tail is reported by read_wal rather than silently accepted.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_199_lsm_wal_append_batch_single_write.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add a Rust integration test using only public APIs: WalWriter::create, append_batch, bytes_written, close, read_wal, repair_wal, and Db::open/write_batch. Build a BTreeMap of expected key/value state from the same op sequence. Measure bytes_written() after appending K batches of M ops each and assert the delta equals the encoded record sizes (linear in K, independent of M beyond payload), and that read_wal returns exactly K batches whose decoded ops match the BTreeMap. Failure cases: (1) append_batch after close returns Error::Closed; (2) a truncated final record makes read_wal report a torn tail and repair_wal truncates it so a reopened Db sees only the committed prefix; (3) a batch containing a key or value longer than u32 is rejected without advancing bytes_written. Assert no state change on rejected batches.

## Measurement
Record bytes_written() before and after each append_batch and the total wall time for K=1,10,100 batches of M=1,10,100 ops. Report bytes per batch and per op, and the ratio of measured bytes to the sum of encoded record lengths. Hypothesis holds if bytes_written delta equals the sum of record lengths within 0 bytes and per-batch time is dominated by batch count rather than op count; falsified if any per-op write or extra sync appears. Also report read_wal batch count and repaired length after a torn tail.

Run full offline Rust and Python suites. Record raw evidence and limits.
