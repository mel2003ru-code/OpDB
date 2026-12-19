//! TASK-122: M6 indexed SSTable reads under block corruption.
//!
//! Builds a multi-block SSTable through the public `Db` API, corrupts one known
//! data block on disk, and checks the documented eager/lazy validation split:
//! `SsTable::open` validates only the footer and the index, so a damaged data
//! block is reported lazily by the read that touches it. Unaffected point
//! lookups keep working, the damaged block and full iteration return
//! `Error::Corrupt`, and failed reads never rewrite the file.

use opdb_core::lsm::db::Db;
use opdb_core::lsm::sstable::SsTable;
use opdb_core::lsm::SyncPolicy;
use opdb_core::Error;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "opdb-task122-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).expect("create temp dir");
        Self(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const FOOTER_LEN: usize = 36;
const INDEX_HEAD: usize = 4;
const INDEX_ENTRY_TAIL: usize = 12;

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// One data block as described by the on-disk index.
struct BlockSpan {
    first_key: Vec<u8>,
    offset: u64,
    len: u32,
}

/// Parses the footer and index of an SSTable file, mirroring the documented
/// layout: footer (36 bytes) -> index (CRC-terminated) -> data blocks.
fn block_spans(bytes: &[u8]) -> Vec<BlockSpan> {
    assert!(bytes.len() >= FOOTER_LEN, "file shorter than footer");
    let footer_at = bytes.len() - FOOTER_LEN;
    let footer = &bytes[footer_at..];
    assert_eq!(&footer[..8], b"OPDBSST\0", "unexpected SSTable magic");
    let index_offset = u64_at(footer, 12) as usize;
    let index_len = u32_at(footer, 20) as usize;
    assert_eq!(index_offset + index_len, footer_at, "index must end at footer");
    let index = &bytes[index_offset..index_offset + index_len];
    let body = &index[..index.len() - 4];
    let count = u32_at(body, 0) as usize;
    let mut at = INDEX_HEAD;
    let mut spans = Vec::with_capacity(count);
    for _ in 0..count {
        let klen = u32_at(body, at) as usize;
        at += 4;
        let first_key = body[at..at + klen].to_vec();
        at += klen;
        let offset = u64_at(body, at);
        let len = u32_at(body, at + 8);
        at += INDEX_ENTRY_TAIL;
        spans.push(BlockSpan { first_key, offset, len });
    }
    assert_eq!(at, body.len(), "index body fully consumed");
    spans
}

/// Independent oracle: `count` keys with a fixed-width, sortable encoding and
/// values large enough that the writer must split them across many blocks.
fn oracle(count: usize) -> BTreeMap<Vec<u8>, Vec<u8>> {
    let mut map = BTreeMap::new();
    for i in 0..count {
        let key = format!("key-{i:05}").into_bytes();
        let value = format!("value-{i:05}-").repeat(24).into_bytes();
        map.insert(key, value);
    }
    map
}

/// Flushes the oracle into one SSTable and returns the database directory.
fn build_table(dir: &Path, oracle: &BTreeMap<Vec<u8>, Vec<u8>>) {
    let mut db = Db::open(dir, SyncPolicy::EveryBatch).expect("open db");
    for (k, v) in oracle {
        db.put(k, v).expect("put");
    }
    db.flush().expect("flush");
    assert_eq!(db.table_count(), 1, "exactly one flushed table");
    db.close().expect("close db");
}

fn sst_path(dir: &Path) -> PathBuf {
    let mut names: Vec<PathBuf> = fs::read_dir(dir)
        .expect("read db dir")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("sst-") && n.ends_with(".sst"))
        })
        .collect();
    names.sort();
    assert_eq!(names.len(), 1, "expected exactly one SSTable file");
    names.pop().unwrap()
}

/// Flips one byte inside the CRC-covered body of the given block.
fn corrupt_block(path: &Path, block: &BlockSpan) {
    let mut bytes = fs::read(path).expect("read sstable");
    let start = block.offset as usize;
    let end = start + block.len as usize;
    assert!(end <= bytes.len(), "block span inside file");
    // The last 4 bytes of a block are its CRC; flip a payload byte instead so
    // the CRC mismatch is what the reader must detect.
    let target = start + (block.len as usize - 4) / 2;
    assert!(target < end - 4, "payload byte inside block");
    bytes[target] ^= 0xFF;
    fs::write(path, &bytes).expect("write corrupted sstable");
}

#[test]
fn corrupted_data_block_is_reported_lazily_and_leaves_bytes_unchanged() {
    let dir = TempDir::new("corrupt-block");
    let oracle = oracle(400);
    build_table(dir.path(), &oracle);
    let path = sst_path(dir.path());

    let original = fs::read(&path).expect("read original sstable");
    let spans = block_spans(&original);
    assert!(
        spans.len() >= 3,
        "expected a multi-block table, got {} blocks",
        spans.len()
    );

    // Pick a middle block so both an earlier and a later block stay intact.
    let damaged_index = spans.len() / 2;
    let damaged = &spans[damaged_index];
    let damaged_first = damaged.first_key.clone();
    let damaged_last = spans
        .get(damaged_index + 1)
        .map(|next| next.first_key.clone())
        .unwrap_or_else(|| oracle.keys().next_back().unwrap().clone());

    // Keys that live in the damaged block: from its first key up to (but not
    // including) the next block's first key.
    let damaged_keys: Vec<Vec<u8>> = oracle
        .keys()
        .filter(|k| **k >= damaged_first && **k < damaged_last)
        .cloned()
        .collect();
    assert!(!damaged_keys.is_empty(), "damaged block must hold keys");

    // Keys that live in untouched blocks.
    let safe_keys: Vec<Vec<u8>> = oracle
        .keys()
        .filter(|k| **k < damaged_first || **k >= damaged_last)
        .cloned()
        .collect();
    assert!(!safe_keys.is_empty(), "need keys outside the damaged block");

    corrupt_block(&path, damaged);
    let corrupted = fs::read(&path).expect("read corrupted sstable");
    assert_ne!(corrupted, original, "corruption must change on-disk bytes");

    // Eager validation covers only footer and index: opening still succeeds.
    let table = SsTable::open(&path).expect("open validates footer and index only");
    assert_eq!(table.len(), oracle.len() as u64);

    // Unaffected point lookups still return the oracle values.
    for key in &safe_keys {
        let expected = oracle.get(key).unwrap();
        assert_eq!(
            table.get(key).expect("unaffected lookup"),
            Some(Some(expected.clone())),
            "unaffected key {key:?}"
        );
    }

    // A lookup in the damaged block reports an explicit corruption error.
    let probe = &damaged_keys[0];
    match table.get(probe) {
        Err(Error::Corrupt { offset }) => {
            assert_eq!(offset, damaged.offset, "corruption offset is the block offset");
        }
        other => panic!("expected Corrupt for damaged block, got {other:?}"),
    }

    // Full iteration must fail on the damaged block.
    match table.iter_all() {
        Err(Error::Corrupt { offset }) => {
            assert_eq!(offset, damaged.offset, "iteration reports the damaged block");
        }
        other => panic!("expected Corrupt from iter_all, got {other:?}"),
    }

    // Failed reads never rewrite the file.
    assert_eq!(
        fs::read(&path).expect("read after failed reads"),
        corrupted,
        "failed reads must not change on-disk bytes"
    );
    drop(table);

    // The same lazy behavior is visible through the public Db read path.
    let mut db = Db::open(dir.path(), SyncPolicy::EveryBatch).expect("reopen db");
    for key in &safe_keys {
        let expected = oracle.get(key).unwrap();
        assert_eq!(
            db.try_get(key).expect("db unaffected lookup"),
            Some(expected.clone()),
            "db unaffected key {key:?}"
        );
    }
    match db.try_get(probe) {
        Err(Error::Corrupt { offset }) => assert_eq!(offset, damaged.offset),
        other => panic!("expected Corrupt from Db::try_get, got {other:?}"),
    }
    match db.scan_all(b"") {
        Err(Error::Corrupt { offset }) => assert_eq!(offset, damaged.offset),
        other => panic!("expected Corrupt from Db::scan_all, got {other:?}"),
    }
    assert_eq!(
        fs::read(&path).expect("read after db failed reads"),
        corrupted,
        "failed Db reads must not change on-disk bytes"
    );
    db.close().expect("close db");
}

#[test]
fn absent_key_in_damaged_block_is_also_reported_as_corruption() {
    let dir = TempDir::new("corrupt-absent");
    let oracle = oracle(300);
    build_table(dir.path(), &oracle);
    let path = sst_path(dir.path());

    let original = fs::read(&path).expect("read original sstable");
    let spans = block_spans(&original);
    assert!(spans.len() >= 2, "expected a multi-block table");

    // Damage the last block; a key between its first key and the end of the
    // key space that is not stored anywhere still routes to that block.
    let damaged = spans.last().unwrap();
    let damaged_first = damaged.first_key.clone();
    let damaged_offset = damaged.offset;

    corrupt_block(&path, damaged);
    let corrupted = fs::read(&path).expect("read corrupted sstable");

    let table = SsTable::open(&path).expect("open validates footer and index only");

    // A key that sorts after the damaged block's first key but is absent from
    // the oracle must still be routed to the damaged block and fail loudly
    // rather than looking like a missing key.
    let absent = {
        let mut candidate = damaged_first.clone();
        candidate.push(b'~');
        assert!(!oracle.contains_key(&candidate));
        candidate
    };
    match table.get(&absent) {
        Err(Error::Corrupt { offset }) => assert_eq!(offset, damaged_offset),
        other => panic!("expected Corrupt for absent key in damaged block, got {other:?}"),
    }

    // Keys in earlier, intact blocks still resolve.
    let earlier: Vec<&Vec<u8>> = oracle.keys().filter(|k| **k < damaged_first).collect();
    assert!(!earlier.is_empty(), "need keys in earlier blocks");
    for key in earlier {
        let expected = oracle.get(key).unwrap();
        assert_eq!(
            table.get(key).expect("earlier block lookup"),
            Some(Some(expected.clone()))
        );
    }

    assert_eq!(
        fs::read(&path).expect("read after failed reads"),
        corrupted,
        "failed reads must not change on-disk bytes"
    );
    drop(table);
}
