# TASK-168 — M6 LSM WAL replay: decode records from one buffered read instead of per-record slicing

## Goal
read_wal currently loads the whole WAL into a Vec<u8> and then re-slices it per record; the goal is to make replay decode from a single buffered pass with no per-record allocation of the remaining tail, while keeping identical results for valid, torn-tail, and corrupt inputs. This is a bounded, measurable engine improvement on the recovery path only; the on-disk WAL v1 framing, public signatures, and fail-closed behavior must not change.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/wal.rs. Add only rust/opdb-core/tests/task_168_lsm_wal_replay_single_read.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add a Rust integration test that builds a WAL through the public Db/put/write_batch API (SyncPolicy::Never), closes it, and reopens the directory. Assert that Db::open returns the same key/value set as before close, that a truncated final record still yields the earlier batches plus a torn tail (torn_tail() is Some) and that repair() then allows further writes, and that a corrupted record CRC still fails open with Error::Corrupt. Also assert that a WAL with many small batches replays in the same order as a BTreeMap of the expected keys, and that read_wal on an empty or header-only file returns zero batches with no torn tail.

## Measurement
In the new integration test, write N=2000 single-key batches to one WAL, close, and time Db::open over 20 repetitions. Record the median open time and the number of bytes read from the WAL file (via a counting wrapper or file length check) before and after the change; the change is accepted if median open time does not regress and the replay path performs one read of the file rather than re-slicing per record, with all correctness assertions passing.

Run full offline Rust and Python suites. Record raw evidence and limits.
