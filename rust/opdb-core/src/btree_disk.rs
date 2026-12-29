//! Experimental 4096-byte B-tree disk page codec (not a committed store).
//! Format v0: magic[8], version LE u32, kind u8, reserved[3],
//! page ID LE u64, generation LE u64, entry count LE u16,
//! child count LE u16, payload length LE u32, payload, zero padding,
//! CRC32 LE u32 over the first 4092 bytes.
//! Payload: child IDs (u64 LE), then [key length u16 LE, value length
//! u16 LE, key, value] for each sorted unique key.
//! Not compatible with existing LSM files or the in-memory page arena.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use crate::btree_lock::OwnedLock;

#[cfg(all(test, unix))]
#[path = "../tests/support/task_089_page_lock_drop.rs"]
mod lock_drop_tests;

pub const PAGE_SIZE: usize = 4096;
pub const FORMAT_VERSION: u32 = 0;
pub const MAGIC: &[u8; 8] = b"OPDBBT0\0";
const HEADER_SIZE: usize = 40;
const CRC_OFFSET: usize = PAGE_SIZE - 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CachePolicy { Fifo, Lru }

/// Slot allocation only: excludes allocator rounding, constant fields, the
/// existing offsets map, and decoded result allocations. Open scanning is setup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageCacheStats {
    pub budget_bytes: usize,
    pub allocated_bytes: usize,
    pub slot_bytes: usize,
    pub capacity_pages: usize,
    pub cached_pages: usize,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
    pub page_file_reads: u64,
}

impl PageCacheStats {
    /// Fraction of lookups that missed; zero when no lookup has happened yet.
    pub fn miss_rate(&self) -> f64 {
        let total = self.hits.saturating_add(self.misses);
        if total == 0 { 0.0 } else { self.misses as f64 / total as f64 }
    }

    /// Bytes currently held by cached page slots.
    pub fn bytes_cached(&self) -> usize {
        self.cached_pages.saturating_mul(self.slot_bytes)
    }
}

struct CacheSlot { id: u64, bytes: [u8; PAGE_SIZE] }

#[derive(Clone, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)] ctime: (i64, i64),
}
impl FileStamp {
    fn read(file: &File) -> Option<Self> {
        let m = file.metadata().ok()?;
        Some(Self { len: m.len(), modified: m.modified().ok()?,
            #[cfg(unix)] ctime: {
                use std::os::unix::fs::MetadataExt;
                (m.ctime(), m.ctime_nsec())
            },
        })
    }
}

struct PageCache {
    policy: CachePolicy,
    slots: Vec<CacheSlot>, // oldest to newest; LRU hits move to the end
    stamp: Option<FileStamp>,
    stats: PageCacheStats,
}
impl Default for PageCache {
    fn default() -> Self {
        Self { policy: CachePolicy::Fifo, slots: Vec::new(), stamp: None,
            stats: PageCacheStats { slot_bytes: std::mem::size_of::<CacheSlot>(), ..Default::default() } }
    }
}
impl PageCache {
    fn configured(policy: CachePolicy, budget: usize) -> Result<Self, PageStoreError> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "page cache slot budget exceeds limit");
        if budget > 64 * 1024 * 1024 { return Err(invalid().into()); }
        let mut new = Self::default();
        new.policy = policy;
        new.stats.budget_bytes = budget;
        let count = budget / new.stats.slot_bytes;
        new.slots.try_reserve_exact(count).map_err(io::Error::other)?;
        if new.slots.capacity() * new.stats.slot_bytes > budget { return Err(invalid().into()); }
        Ok(new)
    }
    fn clear(&mut self) { self.slots.clear(); self.stamp = None; }
    fn refresh(&mut self, stamp: Option<FileStamp>) {
        if stamp.is_none() || stamp != self.stamp { self.slots.clear(); }
        self.stamp = stamp;
    }
    fn lookup(&mut self, id: u64) -> Option<[u8; PAGE_SIZE]> {
        let i = self.slots.iter().position(|slot| slot.id == id)?;
        let bytes = self.slots[i].bytes;
        if self.policy == CachePolicy::Lru {
            let slot = self.slots.remove(i);
            self.slots.push(slot);
        }
        Some(bytes)
    }
    fn admit_if_stable(&mut self, id: u64, bytes: [u8; PAGE_SIZE], before: Option<FileStamp>, after: Option<FileStamp>) {
        if before.is_none() || before != after { self.clear(); return; }
        if self.slots.capacity() == 0 { return; }
        self.stamp = after;
        if self.slots.len() == self.slots.capacity() {
            self.slots.remove(0);
            self.stats.evictions = self.stats.evictions.saturating_add(1);
        }
        self.slots.push(CacheSlot { id, bytes }); // never grows beyond reserved slots
    }
    fn stats(&self) -> PageCacheStats {
        let mut s = self.stats;
        s.capacity_pages = self.slots.capacity();
        s.cached_pages = self.slots.len();
        s.allocated_bytes = s.capacity_pages * s.slot_bytes;
        s
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskPage {
    pub id: u64,
    pub generation: u64,
    pub entries: Vec<(Vec<u8>, Vec<u8>)>,
    /// Empty for a leaf, otherwise entries.len() + 1 page IDs.
    pub children: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageError {
    BadLength,
    BadMagic,
    UnsupportedVersion(u32),
    Checksum,
    Malformed,
    TooLarge,
}

/// Errors returned by the append-only B-tree page file.
#[derive(Debug)]
pub enum PageStoreError {
    Io(io::Error),
    Busy,
    Page(PageError),
    /// The file ends partway through a page.
    TruncatedTail { len: u64 },
    DuplicatePageId(u64),
    UnallocatedPageId(u64),
    UnknownPageId(u64),
    UnexpectedFileLength { expected: u64, actual: u64 },
    PageIdExhausted,
    /// An earlier append or sync had an uncertain result; writes are disabled.
    Failed,
}

impl From<io::Error> for PageStoreError {
    fn from(error: io::Error) -> Self { Self::Io(error) }
}

impl From<PageError> for PageStoreError {
    fn from(error: PageError) -> Self { Self::Page(error) }
}

/// Single-owner, append-only storage for encoded 4096-byte B-tree pages.
///
/// The file contains only complete page records. Page IDs are allocated by
/// this handle and map to append offsets; reopening rebuilds that map by
/// decoding and validating every page. This is page storage only: no root is
/// published and no LSM or Lens file is opened.
pub struct PageStore {
    file: std::sync::Arc<OwnedLock>,
    offsets: HashMap<u64, u64>,
    allocated: HashSet<u64>,
    next_id: Option<u64>,
    failed: bool,
    cache: PageCache,
    cache_config: BTreeMap<CachePolicy, usize>,
}

fn lock_page_file(file: File) -> Result<OwnedLock, PageStoreError> {
    match OwnedLock::acquire(file) {
        Ok(lock) => Ok(lock),
        Err(TryLockError::WouldBlock) => Err(PageStoreError::Busy),
        Err(TryLockError::Error(error)) => Err(PageStoreError::Io(error)),
    }
}

impl PageStore {
    /// Creates a new B-tree page file and acquires its lifetime writer lock.
    /// Existing paths are never truncated or reused.
    pub fn create(path: impl AsRef<Path>) -> Result<Self, PageStoreError> {
        let file = OpenOptions::new().read(true).write(true).create_new(true).open(path)?;
        let file = lock_page_file(file)?;
        Ok(Self { file: std::sync::Arc::new(file), offsets: HashMap::new(), allocated: HashSet::new(), next_id: Some(1), failed: false, cache: PageCache::default(), cache_config: BTreeMap::new() })
    }

    /// Opens an existing page file, validates every page and rebuilds the ID map.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, PageStoreError> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        let mut file = lock_page_file(file)?;
        let len = file.metadata()?.len();
        let page_size = u64::try_from(PAGE_SIZE).expect("page size fits u64");
        if len % page_size != 0 {
            return Err(PageStoreError::TruncatedTail { len });
        }
        let mut offsets = HashMap::new();
        let mut max_id = 0u64;
        let mut offset = 0u64;
        while offset < len {
            file.seek(SeekFrom::Start(offset))?;
            let mut bytes = [0u8; PAGE_SIZE];
            file.read_exact(&mut bytes)?;
            let page = decode(&bytes)?;
            if offsets.insert(page.id, offset).is_some() {
                return Err(PageStoreError::DuplicatePageId(page.id));
            }
            max_id = max_id.max(page.id);
            offset = offset.checked_add(page_size).ok_or(PageStoreError::UnexpectedFileLength {
                expected: u64::MAX,
                actual: len,
            })?;
        }
        Ok(Self {
            file: std::sync::Arc::new(file),
            offsets,
            allocated: HashSet::new(),
            next_id: max_id.checked_add(1),
            failed: false,
            cache: PageCache::default(),
            cache_config: BTreeMap::new(),
        })
    }

    fn ensure_healthy(&self) -> Result<(), PageStoreError> {
        if self.failed { Err(PageStoreError::Failed) } else { Ok(()) }
    }

    /// Opt-in, disposable cache. Successful configuration resets all counters;
    /// zero/sub-slot budgets disable allocation. Failure preserves the old cache.
    /// Atomic reconfiguration can temporarily hold old + new slot allocations.
    pub fn configure_cache(&mut self, policy: CachePolicy, budget_bytes: usize) -> Result<(), PageStoreError> {
        self.ensure_healthy()?;
        let new = PageCache::configured(policy, budget_bytes)?;
        self.cache = new;
        self.cache_config.insert(policy, budget_bytes);
        Ok(())
    }

    pub fn cache_stats(&self) -> PageCacheStats { self.cache.stats() }

    /// Policies configured so far, each mapped to the budget it was last
    /// configured with. Failed configurations leave this map unchanged.
    pub fn cache_config(&self) -> &BTreeMap<CachePolicy, usize> { &self.cache_config }

    /// Allocates a unique, nonzero page ID for a subsequent append.
    pub fn allocate_page_id(&mut self) -> Result<u64, PageStoreError> {
        self.ensure_healthy()?;
        let id = self.next_id.ok_or(PageStoreError::PageIdExhausted)?;
        self.next_id = id.checked_add(1);
        self.allocated.insert(id);
        Ok(id)
    }

    /// Appends one allocated page. Published bytes are never overwritten.
    pub fn append_page(&mut self, page: &DiskPage) -> Result<(), PageStoreError> {
        self.ensure_healthy()?;
        if self.offsets.contains_key(&page.id) {
            return Err(PageStoreError::DuplicatePageId(page.id));
        }
        if !self.allocated.remove(&page.id) {
            return Err(PageStoreError::UnallocatedPageId(page.id));
        }
        let bytes = encode(page)?;
        let page_size = u64::try_from(PAGE_SIZE).expect("page size fits u64");
        let count = u64::try_from(self.offsets.len()).map_err(|_| PageStoreError::PageIdExhausted)?;
        let offset = count.checked_mul(page_size).ok_or(PageStoreError::PageIdExhausted)?;
        let actual = self.file.metadata()?.len();
        if actual != offset {
            self.failed = true;
            return Err(PageStoreError::UnexpectedFileLength { expected: offset, actual });
        }
        self.cache.clear();
        let mut file: &File = &self.file;
        if let Err(error) = file.seek(SeekFrom::Start(offset)).and_then(|_| file.write_all(&bytes)) {
            self.failed = true;
            return Err(PageStoreError::Io(error));
        }
        self.offsets.insert(page.id, offset);
        Ok(())
    }

    /// Reads a page by its verified ID. Page bytes are decoded on every read.
    pub fn read_page(&mut self, id: u64) -> Result<DiskPage, PageStoreError> {
        self.ensure_healthy()?;
        let offset = *self.offsets.get(&id).ok_or(PageStoreError::UnknownPageId(id))?;
        let enabled = self.cache.slots.capacity() != 0;
        let before = if enabled { FileStamp::read(&self.file) } else { None };
        self.cache.refresh(before.clone());
        if before.is_some() {
            if let Some(bytes) = self.cache.lookup(id) {
                self.cache.stats.hits = self.cache.stats.hits.saturating_add(1);
                let page = decode(&bytes)?; // CRC/structure checks apply on every hit too
                if page.id != id { return Err(PageStoreError::DuplicatePageId(page.id)); }
                return Ok(page);
            }
        }
        self.cache.stats.misses = self.cache.stats.misses.saturating_add(1);
        self.cache.stats.page_file_reads = self.cache.stats.page_file_reads.saturating_add(1);
        let mut file: &File = &self.file;
        file.seek(SeekFrom::Start(offset))?;
        let mut bytes = [0u8; PAGE_SIZE];
        file.read_exact(&mut bytes)?;
        let page = decode(&bytes)?;
        if page.id != id {
            return Err(PageStoreError::DuplicatePageId(page.id));
        }
        if enabled { self.cache.admit_if_stable(id, bytes, before, FileStamp::read(&self.file)); }
        Ok(page)
    }

    /// Flushes all appended page bytes to the operating system's sync boundary.
    pub fn sync(&mut self) -> Result<(), PageStoreError> {
        self.ensure_healthy()?;
        if let Err(error) = self.file.sync_all() {
            self.failed = true;
            return Err(PageStoreError::Io(error));
        }
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod cache_integrity_tests {
    use super::*;
    #[test]
    fn cached_corruption_and_unstable_or_unknown_stamps_are_not_admitted() {
        let path = std::env::temp_dir().join(format!("opdb090-private-{}",std::process::id()));
        let mut db = PageStore::create(&path).unwrap();
        let id = db.allocate_page_id().unwrap();
        db.append_page(&DiskPage { id, generation:1, entries:vec![], children:vec![] }).unwrap();
        db.configure_cache(CachePolicy::Lru, 2 * db.cache_stats().slot_bytes).unwrap();
        db.read_page(id).unwrap();
        let bytes = db.cache.slots[0].bytes;
        db.cache.slots[0].bytes[2000] ^= 1;
        assert!(matches!(db.read_page(id),Err(PageStoreError::Page(PageError::Checksum))));
        let before = FileStamp::read(&db.file).unwrap();
        let mut after = before.clone(); after.len += 1;
        db.cache.admit_if_stable(id,bytes,Some(before.clone()),Some(after));
        assert_eq!(db.cache_stats().cached_pages,0);
        db.cache.admit_if_stable(id,bytes,None,Some(before));
        assert_eq!(db.cache_stats().cached_pages,0);
        let stamp = FileStamp::read(&db.file);
        db.cache.admit_if_stable(id,bytes,stamp.clone(),stamp);
        db.cache.stats.hits = u64::MAX;
        assert!(db.read_page(id).is_ok());
        assert_eq!(db.cache_stats().hits,u64::MAX);
        drop(db);std::fs::remove_file(path).unwrap();
    }
}

const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut index = 0;
    while index < 256 {
        let mut value = index as u32;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 1 == 1 { (value >> 1) ^ 0xEDB_88320 } else { value >> 1 };
            bit += 1;
        }
        table[index] = value;
        index += 1;
    }
    table
};

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc = (crc >> 8) ^ CRC32_TABLE[((crc ^ u32::from(byte)) & 255) as usize];
    }
    !crc
}

fn valid(page: &DiskPage) -> bool {
    if page.id == 0 || page.generation == 0 {
        return false;
    }
    if !page.children.is_empty()
        && (page.entries.is_empty() || page.children.len() != page.entries.len() + 1)
    {
        return false;
    }
    if page.children.iter().any(|id| *id == 0 || *id == page.id) {
        return false;
    }
    page.entries.windows(2).all(|pair| pair[0].0 < pair[1].0)
}

fn put(out: &mut [u8; PAGE_SIZE], pos: &mut usize, field: &[u8]) -> Result<(), PageError> {
    let end = pos.checked_add(field.len()).ok_or(PageError::TooLarge)?;
    if end > CRC_OFFSET {
        return Err(PageError::TooLarge);
    }
    out[*pos..end].copy_from_slice(field);
    *pos = end;
    Ok(())
}

pub fn encode(page: &DiskPage) -> Result<[u8; PAGE_SIZE], PageError> {
    if !valid(page) {
        return Err(PageError::Malformed);
    }
    let count = u16::try_from(page.entries.len()).map_err(|_| PageError::TooLarge)?;
    let children = u16::try_from(page.children.len()).map_err(|_| PageError::TooLarge)?;
    let mut out = [0u8; PAGE_SIZE];
    out[..8].copy_from_slice(MAGIC);
    out[8..12].copy_from_slice(&FORMAT_VERSION.to_le_bytes());
    out[12] = if page.children.is_empty() { 1 } else { 2 };
    out[16..24].copy_from_slice(&page.id.to_le_bytes());
    out[24..32].copy_from_slice(&page.generation.to_le_bytes());
    out[32..34].copy_from_slice(&count.to_le_bytes());
    out[34..36].copy_from_slice(&children.to_le_bytes());
    let mut pos = HEADER_SIZE;
    for &child in &page.children {
        put(&mut out, &mut pos, &child.to_le_bytes())?;
    }
    for (key, value) in &page.entries {
        let klen = u16::try_from(key.len()).map_err(|_| PageError::TooLarge)?;
        let vlen = u16::try_from(value.len()).map_err(|_| PageError::TooLarge)?;
        put(&mut out, &mut pos, &klen.to_le_bytes())?;
        put(&mut out, &mut pos, &vlen.to_le_bytes())?;
        put(&mut out, &mut pos, key)?;
        put(&mut out, &mut pos, value)?;
    }
    let used = u32::try_from(pos - HEADER_SIZE).map_err(|_| PageError::TooLarge)?;
    out[36..40].copy_from_slice(&used.to_le_bytes());
    let sum = crc32(&out[..CRC_OFFSET]);
    out[CRC_OFFSET..].copy_from_slice(&sum.to_le_bytes());
    Ok(out)
}

fn take<'a>(bytes: &'a [u8], pos: &mut usize, len: usize, end: usize) -> Result<&'a [u8], PageError> {
    let next = pos.checked_add(len).ok_or(PageError::Malformed)?;
    if next > end {
        return Err(PageError::Malformed);
    }
    let result = &bytes[*pos..next];
    *pos = next;
    Ok(result)
}

pub fn decode(bytes: &[u8]) -> Result<DiskPage, PageError> {
    if bytes.len() != PAGE_SIZE {
        return Err(PageError::BadLength);
    }
    if &bytes[..8] != MAGIC {
        return Err(PageError::BadMagic);
    }
    let version = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    if version != FORMAT_VERSION {
        return Err(PageError::UnsupportedVersion(version));
    }
    let expected = u32::from_le_bytes(bytes[CRC_OFFSET..].try_into().unwrap());
    if crc32(&bytes[..CRC_OFFSET]) != expected {
        return Err(PageError::Checksum);
    }
    if (bytes[12] != 1 && bytes[12] != 2) || bytes[13..16] != [0; 3] {
        return Err(PageError::Malformed);
    }
    let id = u64::from_le_bytes(bytes[16..24].try_into().unwrap());
    let generation = u64::from_le_bytes(bytes[24..32].try_into().unwrap());
    let count = u16::from_le_bytes(bytes[32..34].try_into().unwrap()) as usize;
    let nchildren = u16::from_le_bytes(bytes[34..36].try_into().unwrap()) as usize;
    let used = u32::from_le_bytes(bytes[36..40].try_into().unwrap()) as usize;
    let end = HEADER_SIZE.checked_add(used).ok_or(PageError::Malformed)?;
    if end > CRC_OFFSET || bytes[end..CRC_OFFSET].iter().any(|b| *b != 0) {
        return Err(PageError::Malformed);
    }
    // Prevent untrusted counts from allocating unbounded vectors.
    if count > used / 4 || nchildren > used / 8 {
        return Err(PageError::Malformed);
    }
    let mut pos = HEADER_SIZE;
    let mut children = Vec::with_capacity(nchildren);
    for _ in 0..nchildren {
        children.push(u64::from_le_bytes(take(bytes, &mut pos, 8, end)?.try_into().unwrap()));
    }
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let key_len = u16::from_le_bytes(take(bytes, &mut pos, 2, end)?.try_into().unwrap()) as usize;
        let val_len = u16::from_le_bytes(take(bytes, &mut pos, 2, end)?.try_into().unwrap()) as usize;
        let key = take(bytes, &mut pos, key_len, end)?.to_vec();
        let value = take(bytes, &mut pos, val_len, end)?.to_vec();
        entries.push((key, value));
    }
    let page = DiskPage { id, generation, entries, children };
    if pos != end
        || !valid(&page)
        || (bytes[12] == 1) != page.children.is_empty()
    {
        return Err(PageError::Malformed);
    }
    Ok(page)
}

#[derive(Clone, Debug)]
pub struct FrozenPageIndex {
    pairs: std::sync::Arc<Vec<(u64, u64)>>,
    allocated_bytes: usize,
}

impl FrozenPageIndex {
    pub fn offset(&self, id: u64) -> Option<u64> {
        self.pairs.binary_search_by_key(&id, |&(k, _)| k).ok().map(|idx| self.pairs[idx].1)
    }

    pub fn index_bytes(&self) -> usize {
        self.allocated_bytes
    }
}

impl PageStore {
    pub fn frozen_index(&self, budget_bytes: usize) -> Result<FrozenPageIndex, PageStoreError> {
        self.ensure_healthy()?;

        const MAX_BUDGET: usize = 64 * 1024 * 1024;
        if budget_bytes > MAX_BUDGET {
            return Err(PageStoreError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "budget exceeds 64 MiB",
            )));
        }

        let pair_size = std::mem::size_of::<(u64, u64)>();
        let len = self.offsets.len();

        let required_bytes = len.checked_mul(pair_size).ok_or_else(|| {
            PageStoreError::Io(std::io::Error::new(std::io::ErrorKind::Other, "overflow computing required bytes"))
        })?;

        if budget_bytes < required_bytes {
            return Err(PageStoreError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "insufficient budget for index",
            )));
        }

        let mut pairs = Vec::<(u64, u64)>::new();
        pairs.try_reserve_exact(len).map_err(|e| PageStoreError::Io(e.into()))?;

        let actual_capacity_bytes = pairs.capacity().checked_mul(pair_size).ok_or_else(|| {
            PageStoreError::Io(std::io::Error::new(std::io::ErrorKind::Other, "overflow computing capacity bytes"))
        })?;

        if actual_capacity_bytes > budget_bytes {
            return Err(PageStoreError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "allocated capacity exceeds budget",
            )));
        }

        for (&id, &off) in &self.offsets {
            pairs.push((id, off));
        }

        pairs.sort_unstable_by_key(|&(k, _)| k);

        let allocated_bytes = pairs.capacity() * pair_size;
        Ok(FrozenPageIndex {
            pairs: std::sync::Arc::new(pairs),
            allocated_bytes,
        })
    }
}

#[cfg(unix)]
impl PageStore {
    fn read_verified_at(file: &File, offset: u64, expected_id: u64) -> Result<DiskPage, PageStoreError> {
        use std::os::unix::fs::FileExt;
        let mut buf = [0u8; PAGE_SIZE];
        FileExt::read_exact_at(file, &mut buf, offset)?;
        let page = decode(&buf)?;
        if page.id != expected_id {
            return Err(PageStoreError::DuplicatePageId(page.id));
        }
        Ok(page)
    }

    pub fn read_page_at(&self, id: u64) -> Result<DiskPage, PageStoreError> {
        self.ensure_healthy()?;
        let offset = *self.offsets.get(&id).ok_or(PageStoreError::UnknownPageId(id))?;
        Self::read_verified_at(&self.file, offset, id)
    }
}

#[cfg(unix)]
#[derive(Clone)]
pub struct PageReader {
    file: std::sync::Arc<OwnedLock>,
    frozen: FrozenPageIndex,
}

#[cfg(unix)]
impl PageReader {
    pub fn index_bytes(&self) -> usize {
        self.frozen.index_bytes()
    }

    pub fn read_page(&self, id: u64) -> Result<DiskPage, PageStoreError> {
        let offset = match self.frozen.offset(id) {
            Some(offset) => offset,
            None => return Err(PageStoreError::UnknownPageId(id)),
        };
        PageStore::read_verified_at(&self.file, offset, id)
    }
}

#[cfg(unix)]
impl PageStore {
    pub fn reader_snapshot(
        &self,
        index_budget_bytes: usize,
    ) -> Result<PageReader, PageStoreError> {
        let frozen = self.frozen_index(index_budget_bytes)?;
        Ok(PageReader {
            file: std::sync::Arc::clone(&self.file),
            frozen,
        })
    }
}
