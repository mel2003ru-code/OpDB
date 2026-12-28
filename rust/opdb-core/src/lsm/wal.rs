//! LSM write-ahead log (L03 writer, L04 reader). EXPERIMENTAL format.
//!
//! Header: 8 bytes magic `OPDBWAL\0`, u32 LE version 1 (12 bytes).
//! Record: kind u8 (3 = batch), key length u32 (always 0), value length u32 (N),
//! header CRC-32 u32 over the first 9 bytes, value = `encode_ops(ops)`,
//! record CRC-32 u32 over the header, header CRC and value.
//! Legacy v0 is refused without repair, append or migration.
//! One batch is ONE record, so the framing and the checksum protect it as a unit.

use super::SyncPolicy;
use crate::{crc32, decode_ops, try_encode_ops, Error, Op, Result};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;

pub const WAL_MAGIC: &[u8; 8] = b"OPDBWAL\0";
pub const WAL_VERSION: u32 = 1;
pub const WAL_HEADER_LEN: u64 = 12;
const KIND_BATCH: u8 = 3;
const FRAME_HEAD: usize = 9;
const RECORD_HEAD: usize = FRAME_HEAD + 4;

fn header_bytes() -> Vec<u8> {
    let mut h = Vec::with_capacity(WAL_HEADER_LEN as usize);
    h.extend_from_slice(WAL_MAGIC);
    h.extend_from_slice(&WAL_VERSION.to_le_bytes());
    h
}

/// Only a strict prefix of the current file header can be a new, empty interrupted file.
pub(super) fn incomplete_file_header(bytes: &[u8]) -> bool {
    bytes.len() < WAL_HEADER_LEN as usize && header_bytes().starts_with(bytes)
}

fn encode_record(ops: &[Op]) -> Result<Vec<u8>> {
    let payload = try_encode_ops(ops)?;
    crate::check_field_len(payload.len())?;
    let mut rec = Vec::with_capacity(RECORD_HEAD + payload.len() + 4);
    rec.push(KIND_BATCH);
    rec.extend_from_slice(&0u32.to_le_bytes());
    rec.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    let header_crc = crc32(&rec);
    rec.extend_from_slice(&header_crc.to_le_bytes());
    rec.extend_from_slice(&payload);
    let crc = crc32(&rec);
    rec.extend_from_slice(&crc.to_le_bytes());
    Ok(rec)
}

#[cfg(test)]
#[derive(Clone, Copy)]
pub(super) enum AppendFault {
    PartialWrite,
    Sync,
}

#[cfg(test)]
std::thread_local! {
    static APPEND_FAULT: std::cell::Cell<Option<AppendFault>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(super) fn inject_append_fault_once(fault: AppendFault) {
    APPEND_FAULT.with(|slot| slot.set(Some(fault)));
}

pub struct WalWriter {
    file: Option<File>,
    policy: SyncPolicy,
    written: u64,
}

impl WalWriter {
    /// Creates a NEW log file (fails with `Error::Io` when the path exists) and writes the header.
    pub fn create(path: impl AsRef<Path>, policy: SyncPolicy) -> Result<WalWriter> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(path.as_ref())?;
        file.write_all(&header_bytes())?;
        if policy != SyncPolicy::Never {
            file.sync_all()?;
        }
        Ok(WalWriter { file: Some(file), policy, written: WAL_HEADER_LEN })
    }

    /// Continues an existing, intact log. A torn tail gives `Error::TailNotRepaired`
    /// (call `repair_wal` first), damage gives `Error::Corrupt`.
    pub fn open_append(path: impl AsRef<Path>, policy: SyncPolicy) -> Result<WalWriter> {
        let replay = read_wal(path.as_ref())?;
        if replay.torn_tail.is_some() {
            return Err(Error::TailNotRepaired);
        }
        let file = OpenOptions::new().append(true).open(path.as_ref())?;
        Ok(WalWriter { file: Some(file), policy, written: replay.valid_end })
    }

    // Called only under the directory lock, on the same descriptor used for replay.
    pub(super) fn resume(file: File, policy: SyncPolicy, replay: &WalReplay) -> Result<Self> {
        if replay.torn_tail.is_some() {
            return Err(Error::TailNotRepaired);
        }
        if file.metadata()?.len() != replay.valid_end {
            return Err(Error::Corrupt { offset: replay.valid_end });
        }
        Ok(Self { file: Some(file), policy, written: replay.valid_end })
    }

    /// Appends ONE record holding the whole batch; with `EveryBatch` it is synced before returning.
    /// After an uncertain I/O result, this writer cannot accept any more records.
    /// Encoding errors before touching the file do not poison the writer.
    pub fn append_batch(&mut self, ops: &[Op]) -> Result<()> {
        if self.file.is_none() {
            return Err(Error::Closed);
        }
        let rec = encode_record(ops)?;
        let result = (|| -> Result<()> {
            let file = self.file.as_mut().ok_or(Error::Closed)?;
            #[cfg(test)]
            let fault = APPEND_FAULT.with(|slot| slot.take());
            #[cfg(test)]
            if matches!(fault, Some(AppendFault::PartialWrite)) {
                file.write_all(&rec[..5])?;
                return Err(std::io::Error::other("injected partial WAL write").into());
            }
            file.write_all(&rec)?;
            if self.policy == SyncPolicy::EveryBatch {
                #[cfg(test)]
                if matches!(fault, Some(AppendFault::Sync)) {
                    return Err(std::io::Error::other("injected WAL sync failure").into());
                }
                file.sync_data()?;
            }
            Ok(())
        })();
        if result.is_err() {
            self.file = None;
        }
        result?;
        self.written += rec.len() as u64;
        Ok(())
    }

    /// End of the last successful append, including the header. On I/O failure the file may extend beyond this point.
    pub fn bytes_written(&self) -> u64 {
        self.written
    }

    pub fn close(&mut self) -> Result<()> {
        if let Some(f) = self.file.take() {
            if self.policy != SyncPolicy::Never {
                f.sync_all()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct WalReplay {
    pub batches: Vec<Vec<Op>>,
    /// End of the last good record (12 for an empty log).
    pub valid_end: u64,
    /// Offset of an incomplete record at the end of the file, if any.
    pub torn_tail: Option<u64>,
}

/// Reads a whole log. An INCOMPLETE record at the end is reported as `torn_tail`; a COMPLETE record
/// with a wrong checksum, kind or content is `Error::Corrupt { offset }`.
pub fn read_wal(path: impl AsRef<Path>) -> Result<WalReplay> {
    decode_wal(&fs::read(path.as_ref())?)
}

pub(super) fn decode_wal(bytes: &[u8]) -> Result<WalReplay> {
    if bytes.len() < WAL_HEADER_LEN as usize || &bytes[..8] != WAL_MAGIC {
        return Err(Error::BadMagic);
    }
    let version = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    if version != WAL_VERSION {
        return Err(Error::UnsupportedVersion(version));
    }
    let mut batches = Vec::new();
    let mut offset = WAL_HEADER_LEN as usize;
    while offset < bytes.len() {
        let rest = &bytes[offset..];
        let corrupt = || Error::Corrupt { offset: offset as u64 };
        // Even incomplete headers must agree with the fixed kind and zero key length.
        if rest[0] != KIND_BATCH || rest[1..rest.len().min(5)].iter().any(|&b| b != 0) {
            return Err(corrupt());
        }
        if rest.len() < RECORD_HEAD {
            // If part of the header CRC was written, validate that prefix as well.
            if rest.len() > FRAME_HEAD {
                let expected = crc32(&rest[..FRAME_HEAD]).to_le_bytes();
                if !expected.starts_with(&rest[FRAME_HEAD..]) {
                    return Err(corrupt());
                }
            }
            return Ok(WalReplay { batches, valid_end: offset as u64, torn_tail: Some(offset as u64) });
        }
        let stored_header = u32::from_le_bytes(rest[FRAME_HEAD..RECORD_HEAD].try_into().unwrap());
        if crc32(&rest[..FRAME_HEAD]) != stored_header {
            return Err(corrupt());
        }
        let kind = rest[0];
        let klen = u32::from_le_bytes(rest[1..5].try_into().unwrap()) as usize;
        let vlen = u32::from_le_bytes(rest[5..9].try_into().unwrap()) as usize;
        let total = RECORD_HEAD
            .checked_add(klen)
            .and_then(|n| n.checked_add(vlen))
            .and_then(|n| n.checked_add(4))
            .ok_or_else(corrupt)?;
        if total > rest.len() {
            return Ok(WalReplay { batches, valid_end: offset as u64, torn_tail: Some(offset as u64) });
        }
        let body = &rest[..total - 4];
        let stored = u32::from_le_bytes(rest[total - 4..total].try_into().unwrap());
        if crc32(body) != stored || kind != KIND_BATCH || klen != 0 {
            return Err(corrupt());
        }
        match decode_ops(&body[RECORD_HEAD..]) {
            Some(ops) => batches.push(ops),
            None => return Err(corrupt()),
        }
        offset += total;
    }
    Ok(WalReplay { batches, valid_end: offset as u64, torn_tail: None })
}

/// Cuts a torn tail (and syncs). A log without a torn tail is left untouched; a damaged log
/// returns its `Corrupt` error and is never modified.
pub fn repair_wal(path: impl AsRef<Path>) -> Result<()> {
    let replay = read_wal(path.as_ref())?;
    if replay.torn_tail.is_some() {
        let f = OpenOptions::new().write(true).open(path.as_ref())?;
        f.set_len(replay.valid_end)?;
        f.sync_all()?;
    }
    Ok(())
}
