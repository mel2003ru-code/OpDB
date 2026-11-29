# TASK-051 — M6 Rust LSM L10: size-tiered compaction

## Goal
Merge all tables into one when 4 or more exist, dropping tombstones. Depends on TASK-050.

## What to build
`rust/opdb-core/src/lsm/compaction.rs`: `pub fn merge_tables(tables: &[&SsTable]) -> Result<Vec<(Vec<u8>,
Vec<u8>)>>` (input ordered oldest to newest; newest wins; tombstones are dropped because nothing older remains).
Extend `db.rs` (COMPLETE file): `Db::compact(&mut self) -> Result<()>`: writes the merged table as a new sequence number, writes the
manifest listing ONLY it, then deletes the old tables, in that order. `flush` calls `compact` automatically when `table_count() >= 4`.
An empty merge result writes no table and an empty manifest.

## Tests that must exist
`rust/opdb-core/tests/task_051_compaction.rs`, about 200 lines: for 20 seeds the state equals the model before and after each
compaction and after reopen; the file count shrinks to one table; overwritten and deleted data are gone from disk (the total size
of tables after compaction is smaller than before in an overwrite-heavy case); `merge_tables` unit case written by hand.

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
## Current code you build on (checked against main after L09, 2026-11-29)
- `src/lsm/db.rs` `Db` fields: `dir: PathBuf`, `policy: SyncPolicy`, `mem: Memtable`, `wal: Option<WalWriter>`,
  `wal_path: PathBuf`, `wal_seq: u64`, `tables: Vec<(ManifestEntry, SsTable)>` (oldest first), `torn: Option<u64>`,
  `closed: bool`. Methods you keep unchanged: `open`, `torn_tail`, `repair`, `write_batch`, `put`, `delete`,
  `try_get`, `get`, `scan_all`, `scan`, `close`, `table_count`. Private helpers `sst_name(seq)`, `wal_name(seq)`.
  `flush` writes `sst-<wal_seq>.sst`, then the manifest, then a new WAL `wal-<wal_seq+1>.log`, then deletes the old WAL.
- `src/lsm/sstable.rs`: `pub type Entry = (Vec<u8>, Option<Vec<u8>>)`; `write_sstable(path, &[Entry]) -> Result<u64>`
  (keys strictly ascending); `SsTable::open(path)`, `SsTable::iter_all(&self) -> Result<Vec<Entry>>`, `get`, `len`.
- `src/lsm/manifest.rs`: `ManifestEntry { name: String, level: u32, seq: u64 }`,
  `write_manifest(dir, &[ManifestEntry]) -> Result<()>`, `read_manifest(dir)`.

## The one rule that decides correctness: the sequence number of the compacted table
`Db::open` treats every WAL segment whose seq is `<=` the largest table seq in the manifest as already flushed and
DELETES it. Therefore the compacted table MUST get `seq = the largest seq among the tables being merged` (NOT
`wal_seq`, NOT a new larger number): a larger seq would make the next open delete the live WAL and lose every write
made after the compaction. Give it a distinct file name so it cannot collide with a flushed table:
`format!("sst-{seq:08}-c.sst")` (`open` keeps every file the manifest lists). `compact` is a no-op when fewer than
2 tables exist. Order: read and merge all tables, write the merged table (skip it when the merge result is empty),
write the manifest listing ONLY it (or an empty list), then delete the old table files, then update `self.tables`.
`flush` calls `compact()` at its end when `table_count() >= 4`.

## Extra tests the file must include (besides the ones above)
- After a compaction, write more batches WITHOUT flushing, drop the `Db` without `close`, reopen: those writes are
  still there (the live WAL survived). This is the test for the rule above.
- Compacting a store whose keys were all deleted leaves `table_count() == 0`, an empty `scan_all`, and a reopen
  that still accepts writes.

## Scope
Files named above only, about 450 lines or fewer together, one task PR. Standard library only, no `Cargo.toml` change,
no protected files, no paid models. Do not call the engine fast or correct beyond what the tests show.
