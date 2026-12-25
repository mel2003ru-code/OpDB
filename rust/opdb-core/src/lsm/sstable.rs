//! Experimental immutable SSTable writer (L06). Each block and index has a CRC.
use crate::{crc32, Error, Result};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const BLOCK_TARGET: usize = 4096;
const MAGIC: &[u8; 8] = b"OPDBSST\0";

fn invalid(msg: &'static str) -> Error {
    Error::Io(io::Error::new(io::ErrorKind::InvalidInput, msg))
}

fn u32_len(n: usize) -> Result<u32> {
    u32::try_from(n).map_err(|_| invalid("SSTable field exceeds u32"))
}

fn entry_len(k: &[u8], v: &Option<Vec<u8>>) -> Result<usize> {
    let vl = v.as_ref().map_or(0, Vec::len);
    u32_len(k.len())?;
    u32_len(vl)?;
    let n = 9usize.checked_add(k.len()).and_then(|x| x.checked_add(vl))
        .ok_or_else(|| invalid("SSTable entry length overflow"))?;
    u32_len(n.checked_add(4).ok_or_else(|| invalid("SSTable block length overflow"))?)?;
    Ok(n)
}

fn temp_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".tmp");
    PathBuf::from(name)
}

fn append_crc(data: &mut Vec<u8>) {
    let crc = crc32(data);
    data.extend_from_slice(&crc.to_le_bytes());
}

fn write_block(
    file: &mut impl Write, block: &mut Vec<u8>, first: &[u8],
    offset: &mut u64, index: &mut Vec<u8>,
) -> Result<()> {
    append_crc(block);
    let len = u32_len(block.len())?;
    let next = offset.checked_add(u64::from(len))
        .ok_or_else(|| invalid("SSTable offset overflow"))?;
    index.extend_from_slice(&u32_len(first.len())?.to_le_bytes());
    index.extend_from_slice(first);
    index.extend_from_slice(&offset.to_le_bytes());
    index.extend_from_slice(&len.to_le_bytes());
    file.write_all(block)?;
    *offset = next;
    block.clear();
    Ok(())
}

/// Writes sorted, unique byte keys and tombstones. Replaces the target only
/// after the temporary file is complete and synced. Existing .tmp is not ours.
pub fn write_sstable(path: impl AsRef<Path>, entries: &[(Vec<u8>, Option<Vec<u8>>)]) -> Result<u64> {
    let path = path.as_ref();
    if entries.windows(2).any(|w| w[0].0 >= w[1].0) {
        return Err(invalid("SSTable keys must be strictly increasing"));
    }
    for (key, value) in entries {
        entry_len(key, value)?;
    }
    let count = u64::try_from(entries.len()).map_err(|_| invalid("too many entries"))?;
    let tmp = temp_path(path);
    let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    let result = (|| -> Result<u64> {
        let mut block = Vec::new();
        let mut index = vec![0u8; 4];
        let mut first: &[u8] = &[];
        let mut offset = 0u64;
        let mut blocks = 0u32;
        for (key, value) in entries {
            let n = entry_len(key, value)?;
            if !block.is_empty() && block.len().saturating_add(n).saturating_add(4) > BLOCK_TARGET {
                write_block(&mut file, &mut block, first, &mut offset, &mut index)?;
                blocks = blocks.checked_add(1).ok_or_else(|| invalid("too many blocks"))?;
            }
            if block.is_empty() {
                first = key;
            }
            let bytes = value.as_deref().unwrap_or(&[]);
            block.push(u8::from(value.is_some()));
            block.extend_from_slice(&u32_len(key.len())?.to_le_bytes());
            block.extend_from_slice(&u32_len(bytes.len())?.to_le_bytes());
            block.extend_from_slice(key);
            block.extend_from_slice(bytes);
        }
        if !block.is_empty() {
            write_block(&mut file, &mut block, first, &mut offset, &mut index)?;
            blocks = blocks.checked_add(1).ok_or_else(|| invalid("too many blocks"))?;
        }
        index[..4].copy_from_slice(&blocks.to_le_bytes());
        append_crc(&mut index);
        let index_len = u32_len(index.len())?;
        file.write_all(&index)?;
        let mut footer = Vec::with_capacity(36);
        footer.extend_from_slice(MAGIC);
        footer.extend_from_slice(&0u32.to_le_bytes());
        footer.extend_from_slice(&offset.to_le_bytes());
        footer.extend_from_slice(&index_len.to_le_bytes());
        footer.extend_from_slice(&count.to_le_bytes());
        append_crc(&mut footer);
        file.write_all(&footer)?;
        file.sync_all()?;
        offset.checked_add(u64::from(index_len)).and_then(|x| x.checked_add(36))
            .ok_or_else(|| invalid("SSTable file length overflow"))
    })();
    drop(file);
    match result {
        Ok(len) => match fs::rename(&tmp, path) {
            Ok(()) => Ok(len),
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                Err(e.into())
            }
        },
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

// ---- L07: reader --------------------------------------------------------------------------------
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

pub type Entry = (Vec<u8>, Option<Vec<u8>>);
const FOOTER_LEN: usize = 36;
const ENTRY_HEAD: usize = 9;

struct IndexEntry {
    first_key: Vec<u8>,
    offset: u64,
    len: u32,
}

pub struct SsTable {
    file: RefCell<File>,
    index: Vec<IndexEntry>,
    entries: u64,
    cache: RefCell<BlockCache>,
}

/// Opt-in decoded-block cache. `budget_bytes == 0` disables it entirely.
struct BlockCache {
    budget_bytes: usize,
    blocks: BTreeMap<u32, Vec<Entry>>,
    used_bytes: usize,
    hits: u64,
    misses: u64,
}

impl BlockCache {
    fn disabled() -> Self {
        BlockCache { budget_bytes: 0, blocks: BTreeMap::new(), used_bytes: 0, hits: 0, misses: 0 }
    }

    fn enabled(&self) -> bool {
        self.budget_bytes > 0
    }

    fn clear(&mut self) {
        self.blocks.clear();
        self.used_bytes = 0;
    }

    fn lookup(&mut self, i: usize) -> Option<Vec<Entry>> {
        if !self.enabled() {
            return None;
        }
        let key = u32::try_from(i).ok()?;
        match self.blocks.get(&key) {
            Some(block) => {
                self.hits = self.hits.saturating_add(1);
                Some(block.clone())
            }
            None => {
                self.misses = self.misses.saturating_add(1);
                None
            }
        }
    }

    /// Admits a validated block, evicting lowest-index entries until the
    /// running byte total fits the budget. A block larger than the whole
    /// budget is simply not cached.
    fn admit(&mut self, i: usize, block: &[Entry]) {
        if !self.enabled() {
            return;
        }
        let key = match u32::try_from(i) {
            Ok(k) => k,
            Err(_) => return,
        };
        let bytes = block_bytes(block);
        if bytes > self.budget_bytes {
            return;
        }
        if let Some(prev) = self.blocks.remove(&key) {
            self.used_bytes = self.used_bytes.saturating_sub(block_bytes(&prev));
        }
        while self.used_bytes.saturating_add(bytes) > self.budget_bytes {
            let oldest = match self.blocks.keys().next().copied() {
                Some(k) => k,
                None => break,
            };
            if let Some(evicted) = self.blocks.remove(&oldest) {
                self.used_bytes = self.used_bytes.saturating_sub(block_bytes(&evicted));
            }
        }
        self.used_bytes = self.used_bytes.saturating_add(bytes);
        self.blocks.insert(key, block.to_vec());
    }
}

/// Approximate resident size of a decoded block: key and value bytes plus
/// per-entry bookkeeping.
fn block_bytes(block: &[Entry]) -> usize {
    block.iter().fold(0usize, |acc, (k, v)| {
        let vl = v.as_ref().map_or(0, Vec::len);
        acc.saturating_add(k.len()).saturating_add(vl).saturating_add(24)
    })
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// A block cursor with a lower bound known from the index before disk I/O.
pub(super) struct PrefixCursor<'a> {
    table: &'a SsTable,
    prefix: &'a [u8],
    next_block: usize,
    entries: std::vec::IntoIter<Entry>,
}

impl PrefixCursor<'_> {
    pub(super) fn lower_bound(&self) -> Option<&[u8]> {
        if let Some((key, _)) = self.entries.as_slice().first() {
            return key.starts_with(self.prefix).then_some(key.as_slice());
        }
        let index = self.table.index.get(self.next_block)?;
        let key = index.first_key.as_slice();
        if key > self.prefix && !key.starts_with(self.prefix) {
            return None;
        }
        Some(key.max(self.prefix))
    }

    pub(super) fn has_entry(&self) -> bool {
        !self.entries.as_slice().is_empty()
    }

    /// Materialize at most one block. The merge recomputes its minimum
    /// after every such read rather than speculatively reading later blocks.
    pub(super) fn prepare_one_block(&mut self) -> Result<()> {
        if self.has_entry() || self.lower_bound().is_none() {
            return Ok(());
        }
        let block = self.table.cached_block(self.next_block)?;
        self.next_block += 1;
        self.entries = block.into_iter()
            .skip_while(|(k, _)| k.as_slice() < self.prefix)
            .collect::<Vec<_>>().into_iter();
        Ok(())
    }

    pub(super) fn pop_entry(&mut self) -> Option<Entry> {
        self.entries.next()
    }
}

/// Streaming cursor over one SSTable: holds at most one decoded block and
/// verifies the footer entry count when the stream is exhausted.
pub(super) struct TableCursor<'a> {
    table: &'a SsTable,
    next_block: usize,
    buffered: VecDeque<Entry>,
    seen_entries: u64,
}

impl TableCursor<'_> {
    fn fill(&mut self) -> Result<()> {
        if self.buffered.is_empty() && self.next_block < self.table.index.len() {
            let block = self.table.cached_block(self.next_block)?;
            self.next_block += 1;
            self.seen_entries = self.seen_entries
                .checked_add(block.len() as u64)
                .ok_or(Error::Corrupt { offset: 0 })?;
            self.buffered.extend(block);
        }
        Ok(())
    }

    pub(super) fn peek(&mut self) -> Result<Option<&Entry>> {
        self.fill()?;
        Ok(self.buffered.front())
    }

    pub(super) fn next_entry(&mut self) -> Result<Option<Entry>> {
        self.fill()?;
        Ok(self.buffered.pop_front())
    }

    pub(super) fn finish(&mut self) -> Result<()> {
        if self.next_block != self.table.index.len() || !self.buffered.is_empty()
            || self.seen_entries != self.table.entries {
            return Err(Error::Corrupt { offset: 0 });
        }
        Ok(())
    }
}

impl SsTable {
    pub(super) fn prefix_cursor<'a>(&'a self, prefix: &'a [u8]) -> PrefixCursor<'a> {
        let start = self.index.partition_point(|e| e.first_key.as_slice() <= prefix)
            .saturating_sub(1);
        PrefixCursor { table: self, prefix, next_block: start,
            entries: Vec::new().into_iter() }
    }

    pub(super) fn cursor(&self) -> TableCursor<'_> {
        TableCursor { table: self, next_block: 0, buffered: VecDeque::new(), seen_entries: 0 }
    }

    /// Reads and verifies the footer and the index block.
    pub fn open(path: impl AsRef<Path>) -> Result<SsTable> {
        let mut file = File::open(path.as_ref())?;
        let total = file.metadata()?.len();
        if total < FOOTER_LEN as u64 {
            return Err(Error::Corrupt { offset: 0 });
        }
        let footer_at = total - FOOTER_LEN as u64;
        let mut footer = [0u8; FOOTER_LEN];
        file.seek(SeekFrom::Start(footer_at))?;
        file.read_exact(&mut footer)?;
        if &footer[..8] != MAGIC {
            return Err(Error::BadMagic);
        }
        let version = u32_at(&footer, 8);
        if version != 0u32 {
            return Err(Error::UnsupportedVersion(version));
        }
        if crc32(&footer[..32]) != u32_at(&footer, 32) {
            return Err(Error::Corrupt { offset: footer_at });
        }
        let index_offset = u64_at(&footer, 12);
        let index_len = u32_at(&footer, 20) as u64;
        let entries = u64_at(&footer, 24);
        if index_len < 8 || index_offset.checked_add(index_len) != Some(footer_at) {
            return Err(Error::Corrupt { offset: footer_at });
        }
        let mut idx = vec![0u8; index_len as usize];
        file.seek(SeekFrom::Start(index_offset))?;
        file.read_exact(&mut idx)?;
        let bad = Error::Corrupt { offset: index_offset };
        let (body, crc) = idx.split_at(idx.len() - 4);
        if crc32(body) != u32_at(crc, 0) {
            return Err(bad);
        }
        let count = u32_at(body, 0) as usize;
        let mut at = 4usize;
        let mut index: Vec<IndexEntry> = Vec::new();
        let mut expect_offset = 0u64;
        for _ in 0..count {
            if body.len() < at + 4 {
                return Err(Error::Corrupt { offset: index_offset });
            }
            let klen = u32_at(body, at) as usize;
            at += 4;
            if body.len() < at + klen + 12 {
                return Err(Error::Corrupt { offset: index_offset });
            }
            let first_key = body[at..at + klen].to_vec();
            at += klen;
            let offset = u64_at(body, at);
            let len = u32_at(body, at + 8);
            at += 12;
            if offset != expect_offset || len < 4 {
                return Err(Error::Corrupt { offset: index_offset });
            }
            if let Some(prev) = index.last() {
                if prev.first_key >= first_key {
                    return Err(Error::Corrupt { offset: index_offset });
                }
            }
            expect_offset = offset + len as u64;
            index.push(IndexEntry { first_key, offset, len });
        }
        if at != body.len() || expect_offset != index_offset || (count == 0 && entries != 0) {
            return Err(Error::Corrupt { offset: index_offset });
        }
        Ok(SsTable { file: RefCell::new(file), index, entries, cache: RefCell::new(BlockCache::disabled()) })
    }

    /// Number of entries (tombstones included), from the footer.
    pub fn len(&self) -> u64 {
        self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries == 0
    }

    /// Opt-in decoded-block cache bounded by `budget_bytes`. A budget of 0
    /// disables the cache (the default). Successful configuration clears any
    /// previously cached blocks and resets the hit/miss counters.
    pub fn configure_block_cache(&mut self, budget_bytes: usize) -> Result<()> {
        let mut cache = self.cache.borrow_mut();
        cache.budget_bytes = budget_bytes;
        cache.clear();
        cache.hits = 0;
        cache.misses = 0;
        Ok(())
    }

    /// `(hits, misses)` observed by the block cache since configuration.
    pub fn block_cache_stats(&self) -> (u64, u64) {
        let cache = self.cache.borrow();
        (cache.hits, cache.misses)
    }

    /// Serves a validated block from the cache when possible, otherwise reads
    /// and validates it from disk and admits it on success. A block that fails
    /// CRC or entry validation is never admitted and its error is returned
    /// unchanged; a failed read also drops any cached state for that block.
    fn cached_block(&self, i: usize) -> Result<Vec<Entry>> {
        if let Some(block) = self.cache.borrow_mut().lookup(i) {
            return Ok(block);
        }
        match self.read_block(i) {
            Ok(block) => {
                self.cache.borrow_mut().admit(i, &block);
                Ok(block)
            }
            Err(e) => {
                let mut cache = self.cache.borrow_mut();
                if let Ok(key) = u32::try_from(i) {
                    if let Some(stale) = cache.blocks.remove(&key) {
                        cache.used_bytes = cache.used_bytes.saturating_sub(block_bytes(&stale));
                    }
                }
                Err(e)
            }
        }
    }

    fn crc32_fast(data: &[u8]) -> u32 {
        use std::sync::OnceLock;
        static TABLE: OnceLock<[u32; 256]> = OnceLock::new();
        let table = TABLE.get_or_init(|| {
            let mut table = [0u32; 256];
            let mut i = 0usize;
            while i < 256 {
                let mut c = i as u32;
                let mut bit = 0;
                while bit < 8 {
                    c = if c & 1 == 1 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
                    bit += 1;
                }
                table[i] = c;
                i += 1;
            }
            table
        });
        let mut crc = !0u32;
        for &b in data {
            crc = (crc >> 8) ^ table[((crc ^ (b as u32)) & 0xff) as usize];
        }
        !crc
    }

    fn read_block_body(&self, i: usize) -> Result<Vec<u8>> {
        let e = &self.index[i];
        let mut raw = vec![0u8; e.len as usize];
        {
            let mut f = self.file.borrow_mut();
            f.seek(SeekFrom::Start(e.offset))?;
            f.read_exact(&mut raw)?;
        }
        let bad = Error::Corrupt { offset: e.offset };
        let (body, crc) = raw.split_at(raw.len() - 4);
        if Self::crc32_fast(body) != u32_at(crc, 0) {
            return Err(bad);
        }
        Ok(body.to_vec())
    }

    fn read_block(&self, i: usize) -> Result<Vec<Entry>> {
        let e = &self.index[i];
        let body = self.read_block_body(i)?;
        let mut out: Vec<Entry> = Vec::new();
        let mut at = 0usize;
        while at < body.len() {
            if body.len() < at + ENTRY_HEAD {
                return Err(Error::Corrupt { offset: e.offset });
            }
            let flag = body[at];
            let klen = u32_at(&body, at + 1) as usize;
            let vlen = u32_at(&body, at + 5) as usize;
            at += ENTRY_HEAD;
            let end = at.checked_add(klen).and_then(|n| n.checked_add(vlen));
            match end {
                Some(end) if end <= body.len() && (flag == 1 || (flag == 0 && vlen == 0)) => {
                    let key = body[at..at + klen].to_vec();
                    let value = if flag == 1 { Some(body[at + klen..end].to_vec()) } else { None };
                    if let Some(prev) = out.last() {
                        if prev.0 >= key {
                            return Err(Error::Corrupt { offset: e.offset });
                        }
                    }
                    out.push((key, value));
                    at = end;
                }
                _ => return Err(Error::Corrupt { offset: e.offset }),
            }
        }
        if out.first().map(|x| &x.0) != Some(&e.first_key) {
            return Err(Error::Corrupt { offset: e.offset });
        }
        Ok(out)
    }

    fn probe_block(&self, i: usize, key: &[u8]) -> Result<Option<Option<Option<Vec<u8>>>>> {
        let e = &self.index[i];
        let body = self.read_block_body(i)?;
        let mut at = 0usize;
        let mut prev: Option<&[u8]> = None;
        let mut first = true;
        while at < body.len() {
            if body.len() < at + ENTRY_HEAD {
                return Ok(None);
            }
            let flag = body[at];
            let klen = u32_at(&body, at + 1) as usize;
            let vlen = u32_at(&body, at + 5) as usize;
            at += ENTRY_HEAD;
            let end = match at.checked_add(klen).and_then(|n| n.checked_add(vlen)) {
                Some(end) if end <= body.len() && (flag == 1 || (flag == 0 && vlen == 0)) => end,
                _ => return Ok(None),
            };
            let k = &body[at..at + klen];
            if first {
                if k != e.first_key.as_slice() {
                    return Ok(None);
                }
                first = false;
            }
            if let Some(p) = prev {
                if p >= k {
                    return Ok(None);
                }
            }
            prev = Some(k);
            if k == key {
                let value = if flag == 1 {
                    Some(body[at + klen..end].to_vec())
                } else {
                    None
                };
                return Ok(Some(Some(value)));
            }
            if k > key {
                return Ok(Some(None));
            }
            at = end;
        }
        if first {
            return Ok(None);
        }
        Ok(Some(None))
    }

    /// `Ok(None)`: absent. `Ok(Some(None))`: tombstone. `Ok(Some(Some(v)))`: value. Reads ONE block.
    pub fn get(&self, key: &[u8]) -> Result<Option<Option<Vec<u8>>>> {
        let after = self.index.partition_point(|e| e.first_key.as_slice() <= key);
        if after == 0 {
            return Ok(None);
        }
        let i = after - 1;
        if let Some(block) = self.cache.borrow_mut().lookup(i) {
            return Ok(block.into_iter().find(|(k, _)| k.as_slice() == key).map(|(_, v)| v));
        }
        if let Some(found) = self.probe_block(i, key)? {
            if found.is_none() {
                return Ok(None);
            }
        }
        let block = self.read_block(i)?;
        self.cache.borrow_mut().admit(i, &block);
        Ok(block.into_iter().find(|(k, _)| k.as_slice() == key).map(|(_, v)| v))
    }

    /// Every entry in key order; reads and verifies every block and the entry count.
    pub fn iter_all(&self) -> Result<Vec<Entry>> {
        let mut all: Vec<Entry> = Vec::new();
        for i in 0..self.index.len() {
            all.extend(self.cached_block(i)?);
        }
        if all.len() as u64 != self.entries {
            return Err(Error::Corrupt { offset: 0 });
        }
        Ok(all)
    }
}
