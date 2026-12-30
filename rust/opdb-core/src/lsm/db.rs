//! LSM database (L05 memtable + WAL, L08 flush and manifest, reads across tables).
//!
//! `write_batch` appends ONE WAL record, then applies the batch to the memtable. `flush` turns the memtable
//! into an SSTable listed in the MANIFEST and starts a new WAL segment. Opening reads the manifest, opens
//! every listed table and replays the WAL segments newer than the last flush. A torn WAL tail is reported by
//! `torn_tail()` and never cut automatically: writes return `Error::TailNotRepaired` until `repair()`.
//!
//! Files in the directory: `MANIFEST`, `sst-<seq>.sst`, `wal-<seq>.log` (seq is 8 digits). A table is
//! flushed from the WAL segment with the same seq; segments with seq <= the newest table's seq are obsolete.

use super::manifest::{read_manifest, sync_dir, write_manifest, ManifestEntry};
use super::memtable::Memtable;
use super::sstable::{write_sstable, Entry, SsTable};
#[cfg(test)]
use super::wal::read_wal;
use super::wal::{decode_wal, incomplete_file_header, repair_wal, WalWriter};
use super::SyncPolicy;
use crate::{Error, Op, Result};
use std::collections::BTreeMap;
use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};

fn wal_name(seq: u64) -> String {
    format!("wal-{seq:08}.log")
}

fn sst_name(seq: u64) -> String {
    format!("sst-{seq:08}.sst")
}

fn wal_seq_of(name: &str) -> Option<u64> {
    let digits = name.strip_prefix("wal-")?.strip_suffix(".log")?;
    if digits.len() == 8 && digits.bytes().all(|b| b.is_ascii_digit()) {
        digits.parse().ok()
    } else {
        None
    }
}

/// Acquire a lifetime lock before reading or cleaning any database files.
/// On Unix the lock follows the directory inode (including symlink aliases)
/// and survives WAL/manifest rotation without creating a visible file.
/// Windows uses a persistent sibling lock because directory handles cannot
/// be locked by std File::try_lock. The database directory must not be renamed,
/// removed or replaced while open, and non-cooperating writers are unsupported.
fn lock_directory(dir: &Path) -> Result<File> {
    #[cfg(unix)]
    let file = File::open(dir)?;
    #[cfg(windows)]
    let file = {
        let canonical = fs::canonicalize(dir)?;
        let name = canonical.file_name().ok_or_else(||
            std::io::Error::other("LSM database cannot be a filesystem root"))?;
        let mut lock_name = std::ffi::OsString::from(".");
        lock_name.push(name);
        lock_name.push(".opdb-lsm-lock");
        std::fs::OpenOptions::new().read(true).write(true)
            .create(true).truncate(false).open(canonical.with_file_name(lock_name))?
    };
    #[cfg(not(any(unix, windows)))]
    let file: File = return Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported, "LSM exclusive lock unsupported").into());
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(Error::Busy),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

/// Simulated interruption boundaries for recovery tests.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashPoint {
    AfterSstWritten,
    AfterManifestWritten,
    AfterOldFilesDeleted,
}

pub struct Db {
    directory_lock: Option<File>,
    dir: PathBuf,
    policy: SyncPolicy,
    mem: Memtable,
    wal: Option<WalWriter>,
    wal_path: PathBuf,
    wal_seq: u64,
    /// Live tables, oldest first.
    tables: Vec<(ManifestEntry, SsTable)>,
    torn: Option<u64>,
    closed: bool,
    /// Compact automatically at the end of `flush` once this many tables exist (`None`: only `compact()`).
    compact_at: Option<usize>,
    block_budget: usize,
    recovered_orphans: Vec<String>,
    crash_point: Option<CrashPoint>,
}

impl Db {
    /// Opens (creating when needed) the database directory, its tables and replays the live WAL segments.
    pub fn open(dir: impl AsRef<Path>, policy: SyncPolicy) -> Result<Db> {
        let dir = dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir)?;
        let directory_lock = lock_directory(&dir)?;
        let manifest = read_manifest(&dir)?;
        let mut tables = Vec::new();
        let mut flushed = 0u64;
        let listed: Vec<String> = manifest.iter().map(|e| e.name.clone()).collect();
        for entry in manifest {
            flushed = flushed.max(entry.seq);
            let table = SsTable::open(dir.join(&entry.name))?;
            tables.push((entry, table));
        }
        // Persist the currently visible manifest before cleanup. On failure,
        // retain all files for a later recovery attempt.
        sync_dir(&dir)?;
        // Live WAL segments: newer than the last flush, replayed oldest first.
        let mut live: Vec<u64> = Vec::new();
        let mut obsolete = Vec::new();
        let mut incomplete = Vec::new();
        for item in fs::read_dir(&dir)? {
            let item = item?;
            let file_name = item.file_name();
            let name = file_name.to_str().unwrap_or("");
            if let Some(seq) = wal_seq_of(name) {
                if seq > flushed {
                    live.push(seq);
                } else {
                    obsolete.push(item.path()); // flushed already: obsolete
                }
            } else if name.ends_with(".tmp")
                || (name.starts_with("sst-") && name.ends_with(".sst") && !listed.iter().any(|l| l == name))
            {
                // Leftovers of a crashed flush: the manifest is the single source of truth for live tables.
                obsolete.push(item.path());
            }
        }
        live.sort_unstable();
        let mut mem = Memtable::new();
        let mut torn = None;
        let mut wal = None;
        let (wal_seq, wal_path) = match live.last() {
            Some(&last) => (last, dir.join(wal_name(last))),
            None => (flushed + 1, dir.join(wal_name(flushed + 1))),
        };
        for (i, seq) in live.iter().enumerate() {
            let path = dir.join(wal_name(*seq));
            // A crash between creating the file and writing its header leaves a header prefix and no data.
            use std::io::Read;
            let newest = i + 1 == live.len();
            // Fall back to read-only inspection for torn or partial files.
            let mut writer = newest.then(|| File::options().read(true).append(true).open(&path));
            let raw = if let Some(Ok(file)) = writer.as_mut() {
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes)?;
                bytes
            } else {
                fs::read(&path)?
            };
            if incomplete_file_header(&raw) {
                incomplete.push(path);
                continue;
            }
            let replay = decode_wal(&raw)?;
            drop(raw);
            for batch in &replay.batches {
                mem.apply(batch);
            }
            if let Some(file) = writer {
                torn = replay.torn_tail;
                if torn.is_none() {
                    wal = Some(WalWriter::resume(file?, policy, &replay)?);
                }
            } else if let Some(offset) = replay.torn_tail {
                return Err(Error::Corrupt { offset });
            }
        }
        // A corrupt or unsupported live WAL must fail before deleting any file.
        let mut recovered_orphans = Vec::new();
        for path in incomplete {
            fs::remove_file(&path)?;
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                recovered_orphans.push(name.to_owned());
            }
        }
        if wal.is_none() && torn.is_none() {
            wal = Some(WalWriter::create(&wal_path, policy)?);
        }
        for path in obsolete {
            if fs::remove_file(&path).is_ok() {
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    recovered_orphans.push(name.to_owned());
                }
            }
        }
        recovered_orphans.sort();
        sync_dir(&dir)?;
        Ok(Db { directory_lock: Some(directory_lock), dir, policy, mem, wal,
            wal_path, wal_seq, tables, torn, closed: false, compact_at: None,
            block_budget: 0, recovered_orphans, crash_point: None })
    }

    /// Sorted names successfully removed during this open. A removed incomplete
    /// WAL header may have been recreated under the same name.
    pub fn recovered_orphans(&self) -> Vec<String> {
        self.recovered_orphans.clone()
    }

    /// Simulate an interruption immediately after a persistence step.
    #[doc(hidden)]
    pub fn set_crash_point(&mut self, point: Option<CrashPoint>) {
        self.crash_point = point;
    }

    fn interrupt_at(&mut self, point: CrashPoint) -> Result<()> {
        if self.crash_point == Some(point) {
            self.crash_point = None;
            self.closed = true;
            return Err(Error::Closed);
        }
        Ok(())
    }

    /// Offset of an unreplayed damaged WAL tail found at open, until `repair()`.
    pub fn torn_tail(&self) -> Option<u64> {
        self.torn
    }

    /// Cuts the torn tail; the batches replayed at open stay (they are the intact prefix).
    pub fn repair(&mut self) -> Result<()> {
        if self.closed {
            return Err(Error::Closed);
        }
        if self.torn.is_some() {
            repair_wal(&self.wal_path)?;
            self.wal = Some(WalWriter::open_append(&self.wal_path, self.policy)?);
            self.torn = None;
        }
        Ok(())
    }

    /// WAL first, then memtable: a failed append leaves the memtable unchanged.
    pub fn write_batch(&mut self, ops: &[Op]) -> Result<()> {
        if self.closed {
            return Err(Error::Closed);
        }
        if self.torn.is_some() {
            return Err(Error::TailNotRepaired);
        }
        let result = self.wal.as_mut().ok_or(Error::Closed)
            .and_then(|wal| wal.append_batch(ops));
        if let Err(e) = result {
            if matches!(&e, Error::Io(_) | Error::Closed) {
                // A failed append or sync may have changed disk state. Do not
                // accept writes, flush or compact using a stale memtable.
                self.closed = true;
                self.wal = None;
            }
            return Err(e);
        }
        self.mem.apply(ops);
        Ok(())
    }

    pub fn put(&mut self, key: &[u8], value: &[u8]) -> Result<()> {
        self.write_batch(&[Op::Put(key.to_vec(), value.to_vec())])
    }

    pub fn delete(&mut self, key: &[u8]) -> Result<()> {
        self.write_batch(&[Op::Delete(key.to_vec())])
    }

    /// Turns the memtable into an SSTable, lists it in the manifest, then starts a new WAL segment and
    /// removes the old one, in that order. An empty memtable is a no-op. If a step after the manifest write
    /// fails the handle is closed (reopen to continue): the data is safe in the table.
    pub fn flush(&mut self) -> Result<()> {
        if self.closed {
            return Err(Error::Closed);
        }
        if self.torn.is_some() {
            return Err(Error::TailNotRepaired);
        }
        if self.mem.is_empty() {
            return Ok(());
        }
        let seq = self.wal_seq;
        let entries: Vec<Entry> = self.mem.iter().map(|(k, v)| (k.to_vec(), v.map(|x| x.to_vec()))).collect();
        let name = sst_name(seq);
        write_sstable(self.dir.join(&name), &entries)?;
        self.interrupt_at(CrashPoint::AfterSstWritten)?;
        let entry = ManifestEntry { name: name.clone(), level: 0, seq };
        let mut listed: Vec<ManifestEntry> = self.tables.iter().map(|(e, _)| e.clone()).collect();
        listed.push(entry.clone());
        if let Err(e) = write_manifest(&self.dir, &listed) {
            // The new manifest may already be visible. Never delete its table
            // or the previous WAL on an uncertain publication result.
            self.closed = true;
            self.wal = None;
            return Err(e);
        }
        self.interrupt_at(CrashPoint::AfterManifestWritten)?;
        let after = (|| -> Result<(WalWriter, SsTable)> {
            let table = SsTable::open(self.dir.join(&name))?;
            let new_wal = WalWriter::create(self.dir.join(wal_name(seq + 1)), self.policy)?;
            sync_dir(&self.dir)?;
            Ok((new_wal, table))
        })();
        let (new_wal, table) = match after {
            Ok(x) => x,
            Err(e) => {
                self.closed = true;
                self.wal = None;
                return Err(e);
            }
        };
        if let Some(mut old) = self.wal.take() {
            let _ = old.close();
        }
        let _ = fs::remove_file(&self.wal_path);
        self.interrupt_at(CrashPoint::AfterOldFilesDeleted)?;
        self.wal = Some(new_wal);
        self.wal_seq = seq + 1;
        self.wal_path = self.dir.join(wal_name(seq + 1));
        self.tables.push((entry, table));
        if self.block_budget > 0 {
            self.reset_point_caches();
        }
        self.mem = Memtable::new();
        if self.compact_at.map_or(false, |n| self.tables.len() >= n) {
            self.compact()?;
        }
        Ok(())
    }

    /// Turn on size-tiered compaction at the end of `flush` (the design uses 4). Off by default.
    pub fn set_compaction_trigger(&mut self, tables: Option<usize>) {
        self.compact_at = tables.map(|n| n.max(2));
    }

    /// Size-tiered compaction: merges every table into one, drops tombstones, installs it through the manifest,
    /// then deletes the old files. A no-op with fewer than 2 tables. The merged table keeps the LARGEST seq of the
    /// merged ones (a larger seq would make `open` treat the live WAL as flushed and delete it).
    pub fn compact(&mut self) -> Result<()> {
        if self.closed {
            return Err(Error::Closed);
        }
        if self.tables.len() < 2 {
            return Ok(());
        }
        let refs: Vec<&SsTable> = self.tables.iter().map(|(_, t)| t).collect();
        let live = super::compaction::merge_tables(&refs)?;
        let seq = self.tables.iter().map(|(e, _)| e.seq).max().unwrap_or(0);
        let mut listed = Vec::new();
        let mut new_table = None;
        if live.is_empty() {
            // An empty manifest cannot retain the flushed sequence watermark.
            // Retire every obsolete WAL durably while the old manifest still
            // protects the data, before publishing an empty manifest.
            for item in fs::read_dir(&self.dir)? {
                let item = item?;
                if item.file_name().to_str().and_then(wal_seq_of)
                    .map_or(false, |n| n <= seq)
                {
                    fs::remove_file(item.path())?;
                }
            }
            sync_dir(&self.dir)?;
        }
        if !live.is_empty() {
            let name = format!("sst-{seq:08}-c.sst");
            let entries: Vec<Entry> = live.into_iter().map(|(k, v)| (k, Some(v))).collect();
            write_sstable(self.dir.join(&name), &entries)?;
            let entry = ManifestEntry { name: name.clone(), level: 1, seq };
            listed.push(entry.clone());
            new_table = Some(entry);
        }
        self.interrupt_at(CrashPoint::AfterSstWritten)?;
        if let Err(e) = write_manifest(&self.dir, &listed) {
            // Both the old and new table sets are needed until reopen.
            self.closed = true;
            self.wal = None;
            return Err(e);
        }
        self.interrupt_at(CrashPoint::AfterManifestWritten)?;
        let opened = match &new_table {
            Some(entry) => match SsTable::open(self.dir.join(&entry.name)) {
                Ok(t) => Some((entry.clone(), t)),
                Err(e) => {
                    self.closed = true; // the manifest already lists it: reopen to continue
                    return Err(e);
                }
            },
            None => None,
        };
        let keep = new_table.as_ref().map(|e| e.name.clone());
        for (entry, _) in self.tables.drain(..) {
            if Some(&entry.name) != keep.as_ref() {
                let _ = fs::remove_file(self.dir.join(&entry.name));
            }
        }
        self.interrupt_at(CrashPoint::AfterOldFilesDeleted)?;
        self.tables.extend(opened);
        self.reset_point_caches();
        Ok(())
    }

    /// Enable verified point reads from immutable blocks. The handle starts with
    /// caching off. Zero disables it. The budget counts retained block buffers
    /// and offset arrays across all tables. Map, queue and allocator overhead
    /// are excluded. Each table evicts its oldest admitted block first.
    /// A hit returns the verified snapshot without re-reading the file.
    /// Clear the cache or reopen to force fresh reads.
    /// Scans and compaction always read and validate their input from storage.
    pub fn configure_block_cache(&mut self, budget_bytes: usize) -> Result<()> {
        if self.closed {
            return Err(Error::Closed);
        }
        self.block_budget = budget_bytes;
        self.reset_point_caches();
        Ok(())
    }

    fn reset_point_caches(&mut self) {
        // Divide a single budget evenly. Assign any remainder newest first.
        let n = self.tables.len().max(1);
        let (share, extra) = (self.block_budget / n, self.block_budget % n);
        for (i, (_, table)) in self.tables.iter_mut().rev().enumerate() {
            table.configure_point_cache(share + usize::from(i < extra));
        }
    }

    /// (hits, misses, charged bytes) since the last configuration or table
    /// set change. A single query may touch more than one table.
    pub fn block_cache_stats(&self) -> (u64, u64, usize) {
        self.tables.iter().fold((0u64, 0u64, 0usize), |(h, m, bytes), (_, t)| {
            let (hits, misses) = t.block_cache_stats();
            (h.saturating_add(hits), m.saturating_add(misses), bytes + t.cache_bytes())
        })
    }

    /// Number of live SSTables.
    pub fn table_count(&self) -> usize {
        self.tables.len()
    }

    /// Memtable first, then the tables from the newest to the oldest; the first hit wins and a tombstone
    /// ends the search with `None`.
    pub fn try_get(&self, key: &[u8]) -> Result<Option<Vec<u8>>> {
        if self.directory_lock.is_none() {
            return Err(Error::Closed);
        }
        if let Some(hit) = self.mem.get(key) {
            return Ok(hit.map(|v| v.to_vec()));
        }
        for (_, table) in self.tables.iter().rev() {
            if let Some(hit) = table.get(key)? {
                return Ok(hit);
            }
        }
        Ok(None)
    }

    /// Like `try_get`, but panics when a table cannot be read: a damaged table must never look like a
    /// missing key. Use `try_get` where the error should be handled.
    pub fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.try_get(key).expect("lsm: table read failed; use try_get to handle it")
    }

    /// Live entries whose key starts with `prefix`, in byte order, across the memtable and all tables.
    pub fn scan_all(&self, prefix: &[u8]) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        if self.directory_lock.is_none() {
            return Err(Error::Closed);
        }
        let mut merged: BTreeMap<Vec<u8>, Option<Vec<u8>>> = BTreeMap::new();
        for (_, table) in &self.tables {
            for (k, v) in table.iter_all()? {
                if k.starts_with(prefix) {
                    merged.insert(k, v);
                }
            }
        }
        for (k, v) in self.mem.iter() {
            if k.starts_with(prefix) {
                merged.insert(k.to_vec(), v.map(|x| x.to_vec()));
            }
        }
        Ok(merged.into_iter().filter_map(|(k, v)| v.map(|v| (k, v))).collect())
    }

    /// Merge lazy block cursors and the memtable; stop at limit live keys.
    /// A tombstone from the newest source suppresses all older versions.
    pub fn scan_limit(&self, prefix: &[u8], limit: usize) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        if self.directory_lock.is_none() {
            return Err(Error::Closed);
        }
        if limit == 0 { return Ok(Vec::new()); }
        let mut sources: Vec<_> = self.tables.iter()
            .map(|(_, table)| table.prefix_cursor(prefix)).collect();
        let mut mem = self.mem.prefix_iter(prefix).peekable();
        let mut out = Vec::new();
        loop {
            let key = sources.iter().filter_map(|source| source.lower_bound())
                .chain(mem.peek().map(|(k, _)| *k))
                .min().map(|k| k.to_vec());
            let Some(key) = key else { break; };
            let mut prepared = false;
            for source in &mut sources {
                if source.lower_bound() == Some(key.as_slice()) && !source.has_entry() {
                    source.prepare_one_block()?;
                    prepared = true;
                }
            }
            if prepared {
                continue;
            }
            let mut value = None;
            for source in &mut sources {
                if source.lower_bound() == Some(key.as_slice()) {
                    value = source.pop_entry().expect("prepared cursor").1;
                }
            }
            if mem.peek().is_some_and(|(k, _)| *k == key.as_slice()) {
                value = mem.next().unwrap().1.map(|v| v.to_vec());
            }
            if let Some(value) = value {
                out.push((key, value));
                if out.len() == limit { break; }
            }
        }
        Ok(out)
    }

    /// Live memtable entries whose key starts with `prefix` (the tables are NOT consulted: use `scan_all`).
    pub fn scan(&self, prefix: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
        self.mem
            .prefix_iter(prefix)
            .filter_map(|(k, v)| v.map(|v| (k.to_vec(), v.to_vec())))
            .collect()
    }

    pub fn close(&mut self) -> Result<()> {
        self.closed = true;
        if self.block_budget > 0 {
            self.block_budget = 0;
            self.reset_point_caches();
        }
        let result = match self.wal.take() {
            Some(mut w) => w.close(),
            None => Ok(()),
        };
        // Release only after the writer is closed, including when sync failed.
        // On an earlier poisoned operation the lock remains held until close/drop.
        self.directory_lock = None;
        result
    }
}

// Drop WAL and table handles before the lifetime lock, including unwinding.
impl Drop for Db {
    fn drop(&mut self) {
        self.wal = None;
        self.tables.clear();
        self.directory_lock = None;
    }
}

#[cfg(test)]
mod durability_regressions {
    use super::*;
    use super::super::manifest::inject_manifest_error_once;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!(
                "opdb-manifest-fault-{}-{}", std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)));
            fs::create_dir(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn flush_publication_error_preserves_both_versions() {
        for after in [false, true] {
            let dir = Temp::new();
            let mut db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
            db.put(b"a", b"first").unwrap();
            db.put(b"b", b"second").unwrap();
            inject_manifest_error_once(after);
            assert!(matches!(db.flush(), Err(Error::Io(_))));
            assert!(matches!(db.put(b"x", b"unsafe"), Err(Error::Closed)));
            assert!(dir.0.join("wal-00000001.log").exists());
            assert!(dir.0.join("sst-00000001.sst").exists());
            drop(db);
            let mut db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
            assert_eq!(db.table_count(), if after { 1 } else { 0 });
            assert_eq!(db.try_get(b"a").unwrap(), Some(b"first".to_vec()));
            assert_eq!(db.try_get(b"b").unwrap(), Some(b"second".to_vec()));
            assert_eq!(db.try_get(b"x").unwrap(), None);
            db.put(b"c", b"third").unwrap();
            db.close().unwrap();
            drop(db);
            let db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
            assert_eq!(db.try_get(b"c").unwrap(), Some(b"third".to_vec()));
        }
    }

    #[test]
    fn compaction_publication_error_preserves_old_and_new_tables() {
        for after in [false, true] {
            let dir = Temp::new();
            let mut db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
            db.put(b"a", b"old").unwrap();
            db.put(b"b", b"kept").unwrap();
            db.flush().unwrap();
            db.put(b"a", b"new").unwrap();
            db.flush().unwrap();
            db.put(b"c", b"in WAL").unwrap();
            inject_manifest_error_once(after);
            assert!(matches!(db.compact(), Err(Error::Io(_))));
            assert!(matches!(db.put(b"x", b"unsafe"), Err(Error::Closed)));
            for name in ["sst-00000001.sst", "sst-00000002.sst",
                         "sst-00000002-c.sst", "wal-00000003.log"] {
                assert!(dir.0.join(name).exists(), "missing {name}");
            }
            drop(db);
            let mut db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
            assert_eq!(db.table_count(), if after { 1 } else { 2 });
            assert_eq!(db.try_get(b"a").unwrap(), Some(b"new".to_vec()));
            assert_eq!(db.try_get(b"b").unwrap(), Some(b"kept".to_vec()));
            assert_eq!(db.try_get(b"c").unwrap(), Some(b"in WAL".to_vec()));
            assert_eq!(db.try_get(b"x").unwrap(), None);
            db.put(b"d", b"later").unwrap();
            db.close().unwrap();
            drop(db);
            let db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
            assert_eq!(db.try_get(b"d").unwrap(), Some(b"later".to_vec()));
        }
    }
    #[test]
    fn empty_manifest_never_resurrects_obsolete_wal() {
        for after in [false, true] {
            let dir = Temp::new();
            let mut db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
            db.put(b"deleted", b"old value").unwrap();
            let old_wal = dir.0.join("wal-00000001.log");
            let saved = fs::read(&old_wal).unwrap();
            db.flush().unwrap();
            db.delete(b"deleted").unwrap();
            db.flush().unwrap();
            db.put(b"live", b"current WAL").unwrap();

            // Simulate an obsolete WAL left by an earlier failed unlink.
            fs::write(&old_wal, saved).unwrap();
            inject_manifest_error_once(after);
            assert!(matches!(db.compact(), Err(Error::Io(_))));
            assert!(!old_wal.exists());
            assert!(dir.0.join("wal-00000003.log").exists());
            drop(db);

            let mut db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
            assert_eq!(db.table_count(), if after { 0 } else { 2 });
            assert_eq!(db.try_get(b"deleted").unwrap(), None);
            assert_eq!(db.try_get(b"live").unwrap(), Some(b"current WAL".to_vec()));
            db.put(b"later", b"ok").unwrap();
            db.close().unwrap();
            drop(db);
            let db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
            assert_eq!(db.try_get(b"deleted").unwrap(), None);
            assert_eq!(db.try_get(b"later").unwrap(), Some(b"ok".to_vec()));
        }
    }

    #[test]
    fn empty_compaction_does_not_publish_when_obsolete_wal_cleanup_fails() {
        let dir = Temp::new();
        let mut db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
        db.put(b"deleted", b"old value").unwrap();
        db.flush().unwrap();
        db.delete(b"deleted").unwrap();
        db.flush().unwrap();
        let old_wal = dir.0.join("wal-00000001.log");
        // A directory at an obsolete WAL path forces remove_file to fail.
        fs::create_dir(&old_wal).unwrap();
        let original_manifest = fs::read(dir.0.join("MANIFEST")).unwrap();
        assert!(matches!(db.compact(), Err(Error::Io(_))));
        assert_eq!(fs::read(dir.0.join("MANIFEST")).unwrap(), original_manifest);
        assert_eq!(db.table_count(), 2);
        assert_eq!(db.try_get(b"deleted").unwrap(), None);
        fs::remove_dir(&old_wal).unwrap();
        db.compact().unwrap();
        assert_eq!(db.table_count(), 0);
        drop(db);
        let db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
        assert_eq!(db.try_get(b"deleted").unwrap(), None);
    }

}

#[cfg(test)]
mod wal_failure_regressions {
    use super::*;
    use super::super::wal::{inject_append_fault_once, AppendFault};
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!(
                "opdb-wal-fault-{}-{}", std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)));
            fs::create_dir(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    fn failure_then_recover(fault: AppendFault) {
        let dir = Temp::new();
        let mut db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
        db.put(b"ack", b"before").unwrap();
        let offset = fs::metadata(dir.0.join("wal-00000001.log")).unwrap().len();
        inject_append_fault_once(fault);
        assert!(matches!(db.write_batch(&[
            Op::Put(b"ack".to_vec(), b"uncertain".to_vec()),
            Op::Put(b"new".to_vec(), b"same batch".to_vec()),
        ]), Err(Error::Io(_))));
        assert_eq!(db.try_get(b"ack").unwrap(), Some(b"before".to_vec()));
        assert_eq!(db.try_get(b"new").unwrap(), None);
        assert!(matches!(db.put(b"later", b"must reject"), Err(Error::Closed)));
        assert!(matches!(db.flush(), Err(Error::Closed)));
        assert!(matches!(db.compact(), Err(Error::Closed)));
        assert!(matches!(db.repair(), Err(Error::Closed)));
        drop(db);
        let mut db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
        match fault {
            AppendFault::PartialWrite => {
                assert_eq!(db.torn_tail(), Some(offset));
                assert_eq!(db.try_get(b"ack").unwrap(), Some(b"before".to_vec()));
                assert_eq!(db.try_get(b"new").unwrap(), None);
                assert!(matches!(db.put(b"later", b"blocked"), Err(Error::TailNotRepaired)));
                db.repair().unwrap();
            }
            AppendFault::Sync => {
                // The injection occurs after writing a complete record. An
                // unacknowledged batch may survive, but never only half of it.
                assert_eq!(db.torn_tail(), None);
                assert_eq!(db.try_get(b"ack").unwrap(), Some(b"uncertain".to_vec()));
                assert_eq!(db.try_get(b"new").unwrap(), Some(b"same batch".to_vec()));
            }
        }
        assert_eq!(db.try_get(b"later").unwrap(), None);
        db.put(b"later", b"recovered").unwrap();
        db.close().unwrap();
        drop(db);
        let db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
        assert_eq!(db.try_get(b"later").unwrap(), Some(b"recovered".to_vec()));
    }

    #[test]
    fn partial_append_poisoning_requires_reopen_and_repair() {
        failure_then_recover(AppendFault::PartialWrite);
    }

    #[test]
    fn uncertain_sync_poisoning_preserves_atomic_batch() {
        failure_then_recover(AppendFault::Sync);
    }

    #[test]
    fn direct_wal_writer_cannot_append_after_io_failure() {
        for fault in [AppendFault::PartialWrite, AppendFault::Sync] {
            let dir = Temp::new();
            let path = dir.0.join("direct.log");
            let mut wal = WalWriter::create(&path, SyncPolicy::EveryBatch).unwrap();
            let ack = vec![Op::Put(b"a".to_vec(), b"ack".to_vec())];
            wal.append_batch(&ack).unwrap();
            let offset = wal.bytes_written();
            inject_append_fault_once(fault);
            assert!(matches!(wal.append_batch(&[Op::Delete(b"a".to_vec())]), Err(Error::Io(_))));
            assert_eq!(wal.bytes_written(), offset);
            let len = fs::metadata(&path).unwrap().len();
            assert!(matches!(wal.append_batch(&ack), Err(Error::Closed)));
            assert_eq!(fs::metadata(&path).unwrap().len(), len);
            drop(wal);
            let replay = read_wal(&path).unwrap();
            assert_eq!(replay.batches.first(), Some(&ack));
            match fault {
                AppendFault::PartialWrite => {
                    assert_eq!(replay.torn_tail, Some(offset));
                    assert_eq!(replay.batches.len(), 1);
                }
                AppendFault::Sync => {
                    assert_eq!(replay.torn_tail, None);
                    assert_eq!(replay.batches.len(), 2);
                    assert_eq!(replay.batches[1], vec![Op::Delete(b"a".to_vec())]);
                }
            }
        }
    }
}
