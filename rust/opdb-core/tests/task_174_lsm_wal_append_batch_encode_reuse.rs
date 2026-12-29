//! TASK-174: falsifiable hypothesis on per-batch record re-encoding in
//! `WalWriter::append_batch`.
//!
//! The experiment compares two public paths for batch sizes 1, 4 and 8:
//! * per-call path: `WalWriter::append_batch(&ops)` for `N = 2000` identical
//!   batches;
//! * pre-encoded control: one valid batch record is produced by a public
//!   `WalWriter::append_batch` call, its framed bytes are captured from the
//!   WAL file, and those identical bytes are appended `N` times with `std::fs`
//!   to a fresh WAL header.
//!
//! All measurements use observable public behavior only: wall time,
//! `WalWriter::bytes_written()`, file length and `read_wal()` replay.  The
//! hypothesis is supported when the encode share is at least 10% for at least
//! one batch size and the control path is not slower than the per-call path
//! beyond a fixed tolerance.  A rejected hypothesis is recorded in the evidence
//! map and does not fail the invariant assertions (same rule as TASK-164).

use opdb_core::lsm::db::Db;
use opdb_core::lsm::wal::{read_wal, WalWriter};
use opdb_core::lsm::SyncPolicy;
use opdb_core::{check_field_len, Error, Op, MAX_FIELD_LEN};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

const BATCHES: usize = 2000;
const KEY_LEN: usize = 32;
const VALUE_LEN: usize = 64;
const BATCH_SIZES: [usize; 3] = [1, 4, 8];
/// Hypothesis threshold: encode share must reach 10.00% (1000 basis points).
const ENCODE_SHARE_THRESHOLD_BPS: i64 = 1000;
/// The control path must not be slower than per-call by more than 100%.
const CONTROL_SLOWDOWN_TOLERANCE_BPS: i64 = 10_000;
/// 1-byte kind + 4-byte zero key length + 4-byte payload length + 4-byte
/// header CRC + 0-byte payload + 4-byte record CRC.
const EMPTY_RECORD_BYTES: u64 = 17;
static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

/// A temporary directory that removes itself on drop. No external crates.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "opdb-task174-{}-{}-{}",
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

    fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn make_key(index: usize) -> Vec<u8> {
    let key = format!("key-{:028}", index).into_bytes();
    assert_eq!(key.len(), KEY_LEN, "key must have fixed 32-byte length");
    key
}

fn make_value(index: usize) -> Vec<u8> {
    let value = format!("value-{:058}", index).into_bytes();
    assert_eq!(value.len(), VALUE_LEN, "value must have fixed 64-byte length");
    value
}

fn make_batch(count: usize) -> Vec<Op> {
    (0..count)
        .map(|i| Op::Put(make_key(i), make_value(i)))
        .collect()
}

#[derive(Debug, Clone, Copy)]
struct Timing {
    elapsed_ns: u128,
    bytes: u64,
}

/// Run N public `append_batch` calls and verify the resulting WAL by replay.
fn measure_per_call(path: &Path, ops: &[Op]) -> Timing {
    let mut wal = WalWriter::create(path, SyncPolicy::Never).expect("create WAL");
    let before = wal.bytes_written();
    let start = Instant::now();
    for _ in 0..BATCHES {
        wal.append_batch(ops).expect("append_batch must succeed");
    }
    let elapsed_ns = start.elapsed().as_nanos();
    let final_bytes = wal.bytes_written();
    let delta_bytes = final_bytes - before;
    wal.close().expect("close WAL");
    assert_eq!(
        fs::metadata(path).expect("WAL metadata").len(),
        final_bytes,
        "bytes_written must match final file length"
    );
    let replay = read_wal(path).expect("read_wal per-call");
    assert_eq!(replay.batches.len(), BATCHES, "per-call batch count");
    assert!(replay.torn_tail.is_none(), "per-call WAL torn tail");
    assert_eq!(replay.valid_end, final_bytes, "per-call valid_end");
    assert_eq!(
        replay.batches[0].as_slice(),
        ops,
        "per-call first batch content"
    );
    assert_eq!(
        replay.batches[BATCHES - 1].as_slice(),
        ops,
        "per-call last batch content"
    );
    Timing {
        elapsed_ns,
        bytes: delta_bytes,
    }
}

/// Obtain one encoded frame via a public `append_batch`, then append exactly
/// those pre-encoded bytes N times with `std::fs` and verify the replay.
fn measure_preencoded_control(dir: &TempDir, tag: &str, ops: &[Op]) -> Timing {
    let probe_path = dir.file(&format!("probe-{tag}.wal"));
    let mut probe = WalWriter::create(&probe_path, SyncPolicy::Never).expect("create probe WAL");
    let header_len = probe.bytes_written();
    probe
        .append_batch(ops)
        .expect("probe append_batch must succeed");
    let frame_len = probe.bytes_written() - header_len;
    probe.close().expect("close probe WAL");
    let encoded = fs::read(&probe_path).expect("read probe WAL");
    assert_eq!(
        encoded.len() as u64,
        header_len + frame_len,
        "probe file must contain header plus one frame"
    );
    let header = &encoded[..header_len as usize];
    let frame = &encoded[header_len as usize..];
    assert_eq!(frame.len() as u64, frame_len, "captured frame length");

    let control_path = dir.file(&format!("control-{tag}.wal"));
    let mut control = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&control_path)
        .expect("create control WAL");
    control.write_all(header).expect("write WAL header");
    let start = Instant::now();
    for _ in 0..BATCHES {
        control
            .write_all(frame)
            .expect("append pre-encoded control frame");
    }
    let elapsed_ns = start.elapsed().as_nanos();
    control.flush().expect("flush control WAL");
    drop(control);

    let expected_bytes = header_len + frame_len * BATCHES as u64;
    assert_eq!(
        fs::metadata(&control_path)
            .expect("control metadata")
            .len(),
        expected_bytes,
        "control file length"
    );
    let replay = read_wal(&control_path).expect("read_wal control");
    assert_eq!(replay.batches.len(), BATCHES, "control batch count");
    assert!(replay.torn_tail.is_none(), "control WAL torn tail");
    assert_eq!(replay.valid_end, expected_bytes, "control valid_end");
    assert_eq!(
        replay.batches[0].as_slice(),
        ops,
        "control first batch content"
    );
    assert_eq!(
        replay.batches[BATCHES - 1].as_slice(),
        ops,
        "control last batch content"
    );
    Timing {
        elapsed_ns,
        bytes: frame_len * BATCHES as u64,
    }
}

fn encode_share_bps(per_call_ns: u128, control_ns: u128) -> i64 {
    let denominator = per_call_ns.max(1) as i128;
    let numerator = per_call_ns as i128 - control_ns as i128;
    (numerator * 10_000 / denominator)
        .clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

#[test]
fn task_174_append_batch_encode_reuse_hypothesis() {
    let dir = TempDir::new("bench");
    let mut evidence: BTreeMap<String, i64> = BTreeMap::new();
    let mut any_supported = false;

    for size in BATCH_SIZES {
        let ops = make_batch(size);
        let per_call_path = dir.file(&format!("per-call-{size}.wal"));
        let per_call = measure_per_call(&per_call_path, &ops);
        let control = measure_preencoded_control(&dir, &format!("size-{size}"), &ops);

        assert_eq!(
            per_call.bytes, control.bytes,
            "per-call and control must write the same WAL bytes for size {size}"
        );
        assert!(
            per_call.elapsed_ns > 0 && control.elapsed_ns > 0,
            "timings must be positive for size {size}"
        );

        let share_bps = encode_share_bps(per_call.elapsed_ns, control.elapsed_ns);
        let slowdown_bps = (-share_bps).max(0);
        assert!(
            slowdown_bps <= CONTROL_SLOWDOWN_TOLERANCE_BPS,
            "control path slower than per-call path by {} bps (tolerance {} bps) for size {size}",
            slowdown_bps,
            CONTROL_SLOWDOWN_TOLERANCE_BPS
        );
        let supported = share_bps >= ENCODE_SHARE_THRESHOLD_BPS;
        any_supported |= supported;

        evidence.insert(
            format!("size-{size}.per_call_ns"),
            i64::try_from(per_call.elapsed_ns).expect("per-call timing fits i64"),
        );
        evidence.insert(
            format!("size-{size}.control_ns"),
            i64::try_from(control.elapsed_ns).expect("control timing fits i64"),
        );
        evidence.insert(
            format!("size-{size}.wal_bytes"),
            i64::try_from(per_call.bytes).expect("byte count fits i64"),
        );
        evidence.insert(format!("size-{size}.encode_share_bps"), share_bps);
        evidence.insert(
            format!("size-{size}.supported"),
            if supported { 1 } else { 0 },
        );

        println!(
            "TASK-174 size={size}: per_call_ns={} control_ns={} wal_bytes={} encode_share_bps={} slowdown_bps={} supported={supported}",
            per_call.elapsed_ns, control.elapsed_ns, per_call.bytes, share_bps, slowdown_bps
        );
    }

    evidence.insert("batches".to_string(), BATCHES as i64);
    evidence.insert(
        "encode_share_threshold_bps".to_string(),
        ENCODE_SHARE_THRESHOLD_BPS,
    );
    evidence.insert(
        "control_slowdown_tolerance_bps".to_string(),
        CONTROL_SLOWDOWN_TOLERANCE_BPS,
    );
    evidence.insert(
        "hypothesis_supported".to_string(),
        if any_supported { 1 } else { 0 },
    );

    for size in BATCH_SIZES {
        for metric in [
            "per_call_ns",
            "control_ns",
            "wal_bytes",
            "encode_share_bps",
            "supported",
        ] {
            let key = format!("size-{size}.{metric}");
            assert!(
                evidence.contains_key(&key),
                "recorded evidence must contain {key}"
            );
        }
    }
    assert!(evidence.contains_key("hypothesis_supported"));
}

#[test]
fn append_batch_contract_cases() {
    let dir = TempDir::new("contracts");
    let path = dir.file("contracts.wal");
    let mut wal = WalWriter::create(&path, SyncPolicy::Never).expect("create WAL");
    let before_empty = wal.bytes_written();
    wal.append_batch(&[])
        .expect("empty ops slice must succeed");
    let after_empty = wal.bytes_written();
    assert_eq!(
        after_empty - before_empty,
        EMPTY_RECORD_BYTES,
        "empty ops slice must add exactly one framed empty batch record"
    );
    assert_eq!(after_empty, before_empty + EMPTY_RECORD_BYTES);

    // MAX_FIELD_LEN+1 cannot be materialized as a Vec without a multi-GiB
    // allocation, so verify the public checked-length boundary directly.
    let too_large = MAX_FIELD_LEN
        .checked_add(1)
        .expect("usize must be wider than the u32 field limit");
    let len_error = check_field_len(too_large).expect_err("oversized field must fail");
    assert!(
        matches!(len_error, Error::TooLarge { len } if len == too_large),
        "oversized field must return Error::TooLarge, got {len_error:?}"
    );

    let before_close = wal.bytes_written();
    wal.close().expect("close WAL");
    let closed_error = wal
        .append_batch(&make_batch(1))
        .expect_err("append after close must fail");
    assert!(
        matches!(closed_error, Error::Closed),
        "closed writer must return Error::Closed, got {closed_error:?}"
    );
    assert_eq!(
        wal.bytes_written(),
        before_close,
        "closed writer must not change bytes_written"
    );

    let replay = read_wal(&path).expect("read contract WAL");
    assert_eq!(replay.batches.len(), 1, "empty record replay count");
    assert!(replay.batches[0].is_empty(), "empty record replay content");
    assert!(replay.torn_tail.is_none(), "contract WAL torn tail");
    assert_eq!(replay.valid_end, after_empty, "contract WAL valid_end");
}

#[test]
fn db_write_batch_persists_one_wal_batch() {
    let dir = TempDir::new("db");
    let db_dir = dir.path().join("lsm");
    let ops = make_batch(4);
    let mut db = Db::open(&db_dir, SyncPolicy::Never).expect("open Db");
    db.write_batch(&ops).expect("Db::write_batch");
    db.close().expect("close Db");

    let wal_path = db_dir.join("wal-00000001.log");
    let replay = read_wal(&wal_path).expect("read Db WAL");
    assert_eq!(replay.batches.len(), 1, "Db batch count");
    assert_eq!(replay.batches[0].as_slice(), ops.as_slice());
    assert!(replay.torn_tail.is_none(), "Db WAL torn tail");

    let db = Db::open(&db_dir, SyncPolicy::Never).expect("reopen Db");
    for op in &ops {
        if let Op::Put(key, value) = op {
            assert_eq!(
                db.get(key).as_deref(),
                Some(value.as_slice()),
                "reopened Db must return the written value"
            );
        }
    }
}
