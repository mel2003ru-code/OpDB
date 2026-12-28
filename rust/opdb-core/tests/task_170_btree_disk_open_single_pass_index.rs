//! TASK-170: PageStore::open builds the offset index and allocation state in
//! one sequential pass. These tests use only the public API and compare the
//! reopened store against an independent BTreeMap oracle.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use opdb_core::btree_disk::{
    DiskPage, PageError, PageStore, PageStoreError, PAGE_SIZE,
};

const N: u64 = 512;
const OPEN_ITERATIONS: usize = 20;

/// Unique scratch directory per test, removed on drop.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "opdb-task170-{}-{}-{}",
            tag,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Deterministic page body for page `id`: a leaf with a few sorted entries.
fn page_for(id: u64) -> DiskPage {
    let mut entries = Vec::new();
    for slot in 0..4u64 {
        let key = format!("key-{:04}-{:02}", id, slot).into_bytes();
        let value = format!("value-{:04}-{:02}-payload", id, slot).into_bytes();
        entries.push((key, value));
    }
    DiskPage {
        id,
        generation: id.wrapping_mul(7).wrapping_add(1),
        entries,
        children: Vec::new(),
    }
}

/// Builds a store with N pages through the public API and returns the path.
fn build_store(path: &Path) -> BTreeMap<u64, DiskPage> {
    let mut oracle = BTreeMap::new();
    let mut store = PageStore::create(path).expect("create store");
    for _ in 0..N {
        let id = store.allocate_page_id().expect("allocate id");
        let page = page_for(id);
        store.append_page(&page).expect("append page");
        oracle.insert(id, page);
    }
    store.sync().expect("sync store");
    drop(store);
    oracle
}

fn median_nanos(mut samples: Vec<u128>) -> u128 {
    samples.sort_unstable();
    let mid = samples.len() / 2;
    if samples.len() % 2 == 1 {
        samples[mid]
    } else {
        (samples[mid - 1] + samples[mid]) / 2
    }
}

#[test]
fn open_rebuilds_index_and_allocation_state_in_one_pass() {
    let dir = TempDir::new("open");
    let path = dir.file("store.opdb");
    let oracle = build_store(&path);
    assert_eq!(oracle.len() as u64, N);

    let len = fs::metadata(&path).expect("metadata").len();
    assert_eq!(len, N * PAGE_SIZE as u64, "store must hold exactly N pages");

    // (1) Reopen and verify every page byte-identically against the oracle.
    let mut store = PageStore::open(&path).expect("reopen store");
    for (&id, expected) in &oracle {
        let actual = store.read_page(id).expect("read page");
        assert_eq!(&actual, expected, "page {id} must round-trip identically");
    }
    // Unknown ids are still rejected after the rebuild.
    assert!(matches!(
        store.read_page(N + 1),
        Err(PageStoreError::UnknownPageId(id)) if id == N + 1
    ));
    // next_id must be max_id + 1.
    let next = store.allocate_page_id().expect("allocate after reopen");
    assert_eq!(next, N + 1, "next allocated id must be max_id + 1");
    drop(store);

    // (2) A truncated copy fails with TruncatedTail.
    let truncated = dir.file("truncated.opdb");
    let mut bytes = fs::read(&path).expect("read store bytes");
    bytes.truncate(bytes.len() - 17);
    fs::write(&truncated, &bytes).expect("write truncated copy");
    match PageStore::open(&truncated) {
        Err(PageStoreError::TruncatedTail { len }) => {
            assert_eq!(len, bytes.len() as u64);
        }
        other => panic!("expected TruncatedTail, got {:?}", other.map(|_| "Ok")),
    }

    // (3) A copy whose page id field duplicates an earlier id fails with
    // DuplicatePageId. Page id lives at bytes 16..24 of each page record, and
    // the record CRC covers bytes 0..4092, so the id rewrite must be followed
    // by recomputing the trailing CRC32 (IEEE, reflected, init/final !0) to
    // keep the page structurally valid and reach the duplicate-id check.
    let duplicate = dir.file("duplicate.opdb");
    let mut bytes = fs::read(&path).expect("read store bytes");
    let first_id = *oracle.keys().next().expect("first id");
    let second_page = PAGE_SIZE;
    bytes[second_page + 16..second_page + 24].copy_from_slice(&first_id.to_le_bytes());
    let crc = crc32_ieee(&bytes[second_page..second_page + PAGE_SIZE - 4]);
    bytes[second_page + PAGE_SIZE - 4..second_page + PAGE_SIZE]
        .copy_from_slice(&crc.to_le_bytes());
    fs::write(&duplicate, &bytes).expect("write duplicate copy");
    match PageStore::open(&duplicate) {
        Err(PageStoreError::DuplicatePageId(id)) => assert_eq!(id, first_id),
        other => panic!("expected DuplicatePageId, got {:?}", other.map(|_| "Ok")),
    }

    // (4) A copy with a flipped byte inside a page body fails with the
    // checksum error.
    let corrupt = dir.file("corrupt.opdb");
    let mut bytes = fs::read(&path).expect("read store bytes");
    let body_offset = 3 * PAGE_SIZE + 200;
    bytes[body_offset] ^= 0x01;
    fs::write(&corrupt, &bytes).expect("write corrupt copy");
    match PageStore::open(&corrupt) {
        Err(PageStoreError::Page(PageError::Checksum)) => {}
        other => panic!("expected Checksum, got {:?}", other.map(|_| "Ok")),
    }

    // Measurement: median wall-clock nanoseconds of PageStore::open over 20
    // iterations on the 512-page (2 MiB) store.
    let mut samples = Vec::with_capacity(OPEN_ITERATIONS);
    for _ in 0..OPEN_ITERATIONS {
        let start = Instant::now();
        let opened = PageStore::open(&path).expect("timed open");
        let elapsed = start.elapsed().as_nanos();
        drop(opened);
        samples.push(elapsed);
    }
    let median = median_nanos(samples);
    eprintln!(
        "TASK-170 median PageStore::open over {} iterations on {} pages ({} bytes): {} ns",
        OPEN_ITERATIONS,
        N,
        len,
        median
    );
    assert!(median > 0, "median open time must be positive");
}

/// Independent CRC32 (IEEE 802.3, reflected, polynomial 0xEDB88320) used only
/// to repair the checksum of the deliberately duplicated page record.
fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB_88320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}
