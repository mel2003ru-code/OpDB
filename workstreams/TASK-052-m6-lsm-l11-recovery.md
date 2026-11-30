# TASK-052 — M6 Rust LSM L11: recovery of orphans and half-finished flush or compaction

## Goal
`Db::open` cleans up after a crash at every step of flush and compaction. Depends on TASK-051.

## What to build
Extend `rust/opdb-core/src/lsm/db.rs` (COMPLETE file): `open` deletes `*.tmp` files and SSTables that the manifest does not list,
and removes WAL segments older than the manifest's flush point; `Db::recovered_orphans(&self) -> Vec<String>` lists names removed
by the last `open`. Add a test hook, `#[doc(hidden)] pub fn set_crash_point(&mut self, p: Option<CrashPoint>)` with
`pub enum CrashPoint { AfterSstWritten, AfterManifestWritten, AfterOldFilesDeleted }`: when set, the next `flush` or `compact`
returns `Err(Error::Closed)` right after that step WITHOUT doing the later steps (simulating a kill).

## Tests that must exist
`rust/opdb-core/tests/task_052_recovery.rs`, about 200 lines: for flush and for compaction and for each crash point, drop the Db
without `close`, reopen: the state equals either the state before the operation or the state after it (the test knows which one
each crash point must give: `AfterSstWritten` gives the pre-operation state and the SSTable is reported as an orphan;
`AfterManifestWritten` gives the post-operation state and the old files are reported/removed), never a mix, and writes work afterwards.

## Notes checked against the crate
- Everything lives in `rust/opdb-core` (one crate, `Cargo.toml` unchanged, standard library only). LSM modules are
  `rust/opdb-core/src/lsm/<name>.rs`, declared in `rust/opdb-core/src/lsm/mod.rs`. `src/lib.rs` already contains
  `pub mod lsm;` after TASK-042 and is NOT returned again by later tasks.
- From a child module the private items of the crate root are reachable: `crate::crc32(&[u8]) -> u32`, `crate::Op`
  (`Put(Vec<u8>, Vec<u8>)` / `Delete(Vec<u8>)`), `crate::encode_ops(&[Op]) -> Vec<u8>`,
  `crate::decode_ops(&[u8]) -> Option<Vec<Op>>`, `crate::Error`, `crate::Result`. Error variants: `Io(io::Error)`,
  `Busy`, `BadMagic`, `UnsupportedVersion(u32)`, `Corrupt { offset: u64 }`, `TailNotRepaired`, `Closed`.
- `src/lsm/mod.rs` already declares every module (memtable, wal, sstable, manifest, compaction, db) and the `SyncPolicy` enum: DO NOT return or edit `mod.rs` or `lib.rs`; an existing empty stub file for your module already exists: return its COMPLETE new content. Return COMPLETE files for the module file(s) and the test file only.
- Test helpers: copy the `tmp(name)` path helper from `rust/opdb-core/tests/store_tests.rs`; never import from another
  test file and never edit an existing one. Model: `BTreeMap<Vec<u8>, Option<Vec<u8>>>` or `BTreeMap<Vec<u8>, Vec<u8>>`.
  Use a small deterministic generator (an LCG with a fixed seed) instead of a crate for random data.
- Keys are byte strings compared bytewise; empty values are allowed; empty keys are rejected by nothing here.
- Existing tests must pass unchanged. Design: `docs/LSM_DESIGN.md`. The on-disk format is EXPERIMENTAL.
## Current code you build on (checked against main after L10, 2026-11-30)
- `open` ALREADY deletes `*.tmp` files, `sst-*.sst` files the manifest does not list, and WAL segments whose seq is
  `<=` the largest table seq. Your job there: record the names it deletes so `recovered_orphans()` returns them
  (sorted). Do not change what it deletes.
- `flush` steps, in order: (1) `write_sstable(sst-<wal_seq>.sst)`, (2) `write_manifest(...)` listing it,
  (3) `SsTable::open` + `WalWriter::create(wal-<wal_seq+1>.log)`, (4) close and delete the old WAL, (5) update memory.
- `compact` steps, in order: (1) merge and `write_sstable(sst-<maxseq>-c.sst)` (skipped when the result is empty),
  (2) `write_manifest` listing only it, (3) delete the old table files, (4) update `self.tables`.
- Put the crash points exactly here: `AfterSstWritten` = after step 1, `AfterManifestWritten` = after step 2,
  `AfterOldFilesDeleted` = after the deletion step (flush step 4, compact step 3). At a crash point: set
  `self.closed = true` and return `Err(Error::Closed)` immediately, doing nothing else (simulates a kill).
  `set_crash_point(None)` clears it. Add `CrashPoint` and `set_crash_point` to `db.rs` (`#[doc(hidden)]` is enough).

## What each crash point must give after `drop` (no `close`) and `Db::open`
The logical data is the same before and after a flush or a compaction, so the test checks DATA = model at every
point, plus these exact facts:
| operation | point | `table_count()` after reopen | `recovered_orphans()` contains |
| --- | --- | --- | --- |
| flush | AfterSstWritten | as before the flush | the new `sst-<seq>.sst` |
| flush | AfterManifestWritten | before + 1 | the old `wal-<seq>.log` |
| flush | AfterOldFilesDeleted | before + 1 | nothing |
| compact | AfterSstWritten | as before (e.g. 3) | the new `...-c.sst` |
| compact | AfterManifestWritten | 1 | the old table files |
| compact | AfterOldFilesDeleted | 1 | nothing |
After each reopen: a `put` works, a second reopen gives the same data. Use `SyncPolicy::EveryBatch`.

## Scope
Files named above only, about 450 lines or fewer together, one task PR. Standard library only, no `Cargo.toml` change,
no protected files, no paid models. Do not call the engine fast or correct beyond what the tests show.
