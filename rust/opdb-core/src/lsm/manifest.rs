//! LSM manifest (L08): the single source of truth for which SSTables are live. EXPERIMENTAL format.
//!
//! `MANIFEST`: magic `OPDBMAN\0`, version u32 (0), entry count u32, then per table: name length u32, name
//! (UTF-8), level u32, sequence u64; ends with crc32 u32 over everything before it. All integers little-endian.
//! Written as `MANIFEST.tmp`, synced, renamed, then the directory is synced.

use crate::{crc32, Error, Result};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

pub const MANIFEST_NAME: &str = "MANIFEST";
const MAGIC: &[u8; 8] = b"OPDBMAN\0";
const VERSION: u32 = 0;
const MAX_NAME: usize = 255;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestEntry {
    pub name: String,
    pub level: u32,
    /// Sequence number; for a flushed table it is the sequence of the WAL segment it came from.
    pub seq: u64,
}

const HEADER_LEN: usize = 16;
const ENTRY_FIXED_LEN: usize = 4 + 12;
const CRC_LEN: usize = 4;

fn encode(entries: &[ManifestEntry]) -> Result<Vec<u8>> {
    let count = u32::try_from(entries.len()).map_err(|_| invalid("too many tables"))?;
    // Single pass: validate and size each entry once, then serialize into one pre-sized buffer.
    let mut total = HEADER_LEN.checked_add(CRC_LEN).ok_or_else(|| invalid("manifest too large"))?;
    for e in entries {
        if e.name.is_empty() || e.name.len() > MAX_NAME || e.name.contains(['/', '\\', '\0']) {
            return Err(invalid("invalid table name"));
        }
        let name_len = u32::try_from(e.name.len()).map_err(|_| invalid("invalid table name"))?;
        total = total
            .checked_add(ENTRY_FIXED_LEN)
            .and_then(|t| t.checked_add(name_len as usize))
            .ok_or_else(|| invalid("manifest too large"))?;
    }
    let mut out = Vec::new();
    out.try_reserve_exact(total).map_err(|_| invalid("manifest too large"))?;
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // count backfilled below
    for e in entries {
        out.extend_from_slice(&(e.name.len() as u32).to_le_bytes());
        out.extend_from_slice(e.name.as_bytes());
        out.extend_from_slice(&e.level.to_le_bytes());
        out.extend_from_slice(&e.seq.to_le_bytes());
    }
    out[12..16].copy_from_slice(&count.to_le_bytes());
    let crc = crc32(&out);
    out.extend_from_slice(&crc.to_le_bytes());
    Ok(out)
}

fn invalid(msg: &str) -> Error {
    Error::Io(io::Error::new(io::ErrorKind::InvalidInput, msg.to_string()))
}

/// Sync directory entries before deleting files referenced by an older manifest.
/// Windows std File::open does not support directory fsync.
pub(super) fn sync_dir(dir: &Path) -> Result<()> {
    #[cfg(not(windows))]
    File::open(dir)?.sync_all()?;
    #[cfg(windows)]
    let _ = dir;
    Ok(())
}

#[cfg(test)]
std::thread_local! {
    static FAIL_MANIFEST_AT: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(super) fn inject_manifest_error_once(after_rename: bool) {
    FAIL_MANIFEST_AT.with(|p| p.set(Some(after_rename)));
}

#[cfg(test)]
fn manifest_failpoint(after_rename: bool) -> Result<()> {
    FAIL_MANIFEST_AT.with(|p| {
        if p.get() == Some(after_rename) {
            p.set(None);
            Err(io::Error::new(io::ErrorKind::Other, "injected manifest I/O error").into())
        } else {
            Ok(())
        }
    })
}

/// Atomically replaces the manifest. On error the rename may already have
/// happened: callers must retain old and new files, stop writing and reopen.
pub fn write_manifest(dir: impl AsRef<Path>, entries: &[ManifestEntry]) -> Result<()> {
    let dir = dir.as_ref();
    let bytes = encode(entries)?;
    let tmp = dir.join("MANIFEST.tmp");
    let result = (|| -> Result<()> {
        let mut f = OpenOptions::new().write(true).create(true).truncate(true).open(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
        // Persist the new SSTable directory entry before referencing it.
        sync_dir(dir)?;
        #[cfg(test)]
        manifest_failpoint(false)?;
        fs::rename(&tmp, dir.join(MANIFEST_NAME))?;
        #[cfg(test)]
        manifest_failpoint(true)?;
        sync_dir(dir)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Reads the manifest; a missing file is an empty list. Damage is an error, never a silently different list.
pub fn read_manifest(dir: impl AsRef<Path>) -> Result<Vec<ManifestEntry>> {
    let bytes = match fs::read(dir.as_ref().join(MANIFEST_NAME)) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    if bytes.len() < 12 + 4 || &bytes[..8] != MAGIC {
        return Err(Error::BadMagic);
    }
    let version = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    if version != VERSION {
        return Err(Error::UnsupportedVersion(version));
    }
    let (body, crc) = bytes.split_at(bytes.len() - 4);
    if crc32(body) != u32::from_le_bytes(crc.try_into().unwrap()) {
        return Err(Error::Corrupt { offset: 0 });
    }
    let bad = || Error::Corrupt { offset: 0 };
    if body.len() < 16 {
        return Err(bad());
    }
    let count = u32::from_le_bytes(body[12..16].try_into().unwrap()) as usize;
    let mut at = 16usize;
    let mut out = Vec::new();
    for _ in 0..count {
        let end = at.checked_add(4).filter(|e| *e <= body.len()).ok_or_else(bad)?;
        let n = u32::from_le_bytes(body[at..end].try_into().unwrap()) as usize;
        at = end;
        let end = at.checked_add(n).and_then(|e| e.checked_add(12)).filter(|e| *e <= body.len()).ok_or_else(bad)?;
        let name = std::str::from_utf8(&body[at..at + n]).map_err(|_| bad())?.to_string();
        let level = u32::from_le_bytes(body[at + n..at + n + 4].try_into().unwrap());
        let seq = u64::from_le_bytes(body[at + n + 4..at + n + 12].try_into().unwrap());
        at = end;
        out.push(ManifestEntry { name, level, seq });
    }
    if at != body.len() {
        return Err(bad());
    }
    Ok(out)
}
