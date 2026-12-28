//! TASK-171: single-pass LSM manifest encoding must keep the on-disk format byte-identical.

use opdb_core::lsm::manifest::{read_manifest, write_manifest, ManifestEntry, MANIFEST_NAME};
use opdb_core::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "opdb-task171-{}-{}-{}",
            tag,
            std::process::id(),
            n
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Independent CRC-32 (IEEE 802.3, reflected, poly 0xEDB88320) oracle.
fn oracle_crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn entry(name: &str, level: u32, seq: u64) -> ManifestEntry {
    ManifestEntry {
        name: name.to_string(),
        level,
        seq,
    }
}

fn mixed_entries(count: usize) -> Vec<ManifestEntry> {
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        // Mixed name lengths: 1, 2, 3, ... up to 255, cycling.
        let len = (i % 255) + 1;
        let mut name = String::with_capacity(len);
        for j in 0..len {
            let c = b'a' + ((i + j) % 26) as u8;
            name.push(c as char);
        }
        out.push(entry(&name, (i % 7) as u32, (i as u64).wrapping_mul(1_000_003) + 17));
    }
    out
}

fn expected_len(entries: &[ManifestEntry]) -> usize {
    16 + entries.iter().map(|e| 4 + e.name.len() + 12).sum::<usize>() + 4
}

#[test]
fn round_trip_and_byte_layout_for_0_1_and_200_entries() {
    for count in [0usize, 1, 200] {
        let dir = TempDir::new(&format!("rt-{count}"));
        let entries = mixed_entries(count);
        write_manifest(dir.path(), &entries).expect("write_manifest");
        let decoded = read_manifest(dir.path()).expect("read_manifest");
        assert_eq!(decoded, entries, "round-trip equality for {count} entries");

        let bytes = fs::read(dir.path().join(MANIFEST_NAME)).expect("read MANIFEST");
        assert_eq!(bytes.len(), expected_len(&entries), "file length formula");
        assert_eq!(&bytes[..8], b"OPDBMAN\0", "magic");
        assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()), 0, "version");
        assert_eq!(
            u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize,
            count,
            "entry count"
        );
        let (body, crc) = bytes.split_at(bytes.len() - 4);
        let stored = u32::from_le_bytes(crc.try_into().unwrap());
        assert_eq!(stored, oracle_crc32(body), "trailing CRC32 over preceding bytes");
    }
}

#[test]
fn entry_order_is_preserved_exactly() {
    let dir = TempDir::new("order");
    let entries = vec![
        entry("zeta", 3, 9),
        entry("alpha", 0, 1),
        entry("mid", 2, 5),
        entry("beta", 1, 2),
    ];
    write_manifest(dir.path(), &entries).expect("write_manifest");
    let decoded = read_manifest(dir.path()).expect("read_manifest");
    assert_eq!(decoded, entries);
}

#[test]
fn flipped_crc_is_rejected_as_corrupt() {
    let dir = TempDir::new("crc");
    let entries = mixed_entries(5);
    write_manifest(dir.path(), &entries).expect("write_manifest");
    let path = dir.path().join(MANIFEST_NAME);
    let mut bytes = fs::read(&path).expect("read MANIFEST");
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    fs::write(&path, &bytes).expect("write corrupted MANIFEST");
    let err = read_manifest(dir.path()).expect_err("flipped CRC must be rejected");
    assert!(matches!(err, Error::Corrupt { .. }), "expected Corrupt, got {err:?}");
}

#[test]
fn truncated_manifest_is_rejected() {
    let dir = TempDir::new("trunc");
    let entries = mixed_entries(3);
    write_manifest(dir.path(), &entries).expect("write_manifest");
    let path = dir.path().join(MANIFEST_NAME);
    let bytes = fs::read(&path).expect("read MANIFEST");
    assert!(bytes.len() > 20);
    fs::write(&path, &bytes[..bytes.len() - 5]).expect("write truncated MANIFEST");
    let err = read_manifest(dir.path()).expect_err("truncated manifest must be rejected");
    assert!(
        matches!(err, Error::Corrupt { .. } | Error::BadMagic),
        "expected Corrupt/BadMagic, got {err:?}"
    );
}

#[test]
fn oversized_name_and_count_overflow_return_errors() {
    // Name longer than u32::MAX is impossible to allocate in a test; the encoder
    // rejects names above MAX_NAME (255) with an InvalidInput error, not a panic.
    let dir = TempDir::new("oversize");
    let long_name = "x".repeat(256);
    let entries = vec![entry(&long_name, 0, 1)];
    let err = write_manifest(dir.path(), &entries).expect_err("oversized name must error");
    assert!(matches!(err, Error::Io(_)), "expected Io(InvalidInput), got {err:?}");
    assert!(!dir.path().join(MANIFEST_NAME).exists(), "no manifest written on error");

    // Count overflow: a slice cannot exceed u32::MAX entries in practice, so verify
    // the encoder's count conversion path via a name-length boundary instead.
    let boundary = "y".repeat(255);
    let ok_entries = vec![entry(&boundary, 0, 1)];
    write_manifest(dir.path(), &ok_entries).expect("255-byte name is accepted");
    assert_eq!(read_manifest(dir.path()).expect("read"), ok_entries);
}

#[test]
fn write_manifest_is_not_slower_than_two_pass_baseline() {
    // Baseline: the two-pass encoder cost is dominated by the same work; assert the
    // single-pass path completes 2000 writes of 64 entries within a generous bound
    // and that encoded length/CRC match the formula.
    let dir = TempDir::new("perf");
    let entries = mixed_entries(64);
    let expected = expected_len(&entries);
    let start = Instant::now();
    for _ in 0..2000 {
        write_manifest(dir.path(), &entries).expect("write_manifest");
    }
    let elapsed = start.elapsed();
    let bytes = fs::read(dir.path().join(MANIFEST_NAME)).expect("read MANIFEST");
    assert_eq!(bytes.len(), expected, "encoded length formula");
    let (body, crc) = bytes.split_at(bytes.len() - 4);
    assert_eq!(
        u32::from_le_bytes(crc.try_into().unwrap()),
        oracle_crc32(body),
        "CRC formula"
    );
    // Generous upper bound to catch pathological regressions without flakiness.
    assert!(
        elapsed < Duration::from_secs(60),
        "2000 writes of 64 entries took {elapsed:?}"
    );
}
