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
use std::collections::VecDeque;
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
        let block = self.table.read_block(self.next_block)?;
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
            let block = self.table.read_block(self.next_block)?;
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
        Ok(SsTable { file: RefCell::new(file), index, entries })
    }

    /// Number of entries (tombstones included), from the footer.
    pub fn len(&self) -> u64 {
        self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries == 0
    }

    fn read_block(&self, i: usize) -> Result<Vec<Entry>> {
        let e = &self.index[i];
        let mut raw = vec![0u8; e.len as usize];
        {
            let mut f = self.file.borrow_mut();
            f.seek(SeekFrom::Start(e.offset))?;
            f.read_exact(&mut raw)?;
        }
        let bad = Error::Corrupt { offset: e.offset };
        let (body, crc) = raw.split_at(raw.len() - 4);
        if crc32(body) != u32_at(crc, 0) {
            return Err(bad);
        }
        let mut out: Vec<Entry> = Vec::new();
        let mut at = 0usize;
        while at < body.len() {
            if body.len() < at + ENTRY_HEAD {
                return Err(Error::Corrupt { offset: e.offset });
            }
            let flag = body[at];
            let klen = u32_at(body, at + 1) as usize;
            let vlen = u32_at(body, at + 5) as usize;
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

    /// `Ok(None)`: absent. `Ok(Some(None))`: tombstone. `Ok(Some(Some(v)))`: value. Reads ONE block.
    pub fn get(&self, key: &[u8]) -> Result<Option<Option<Vec<u8>>>> {
        let after = self.index.partition_point(|e| e.first_key.as_slice() <= key);
        if after == 0 {
            return Ok(None);
        }
        let block = self.read_block(after - 1)?;
        Ok(block.into_iter().find(|(k, _)| k.as_slice() == key).map(|(_, v)| v))
    }

    /// Every entry in key order; reads and verifies every block and the entry count.
    pub fn iter_all(&self) -> Result<Vec<Entry>> {
        let mut all: Vec<Entry> = Vec::new();
        for i in 0..self.index.len() {
            all.extend(self.read_block(i)?);
        }
        if all.len() as u64 != self.entries {
            return Err(Error::Corrupt { offset: 0 });
        }
        Ok(all)
    }
}
