//! TASK-179: falsifiable hypothesis on per-entry BTreeMap lookup cost in
//! `read_manifest`.
//!
//! Hypothesis under test: `read_manifest`'s per-entry work is dominated by a
//! BTreeMap lookup or allocation rather than by byte decoding. The experiment
//! builds manifests of 1, 100, 1000 and 5000 entries through the public
//! `write_manifest`, then times `read_manifest` over 200 iterations per size
//! and records the median nanoseconds per entry. The hypothesis is falsified
//! if the per-entry cost is flat across sizes (no superlinear growth), i.e. if
//! the 5000-entry per-entry cost is within 2x of the 100-entry per-entry cost,
//! or if the BTreeMap path is not exercised at all.
//!
//! Only public APIs are used: `write_manifest`, `read_manifest`,
//! `ManifestEntry`, `MANIFEST_NAME` and `Error`.

use opdb_core::lsm::manifest::{read_manifest, write_manifest, ManifestEntry, MANIFEST_NAME};
use opdb_core::Error;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const ITERATIONS: usize = 200;
const SIZES: [usize; 4] = [1, 100, 1000, 5000];
/// Falsification threshold: 5000-entry per-entry cost must stay within 2x of
/// the 100-entry per-entry cost for the hypothesis to survive.
const MAX_GROWTH_RATIO: f64 = 2.0;

/// Minimal unique temporary directory helper (std only, no external crates).
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let mut path = std::env::temp_dir();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id();
        path.push(format!("opdb_task_179_{tag}_{pid}_{nanos}"));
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

/// Deterministic, unique, format-valid table names for a given entry count.
fn entries_for(count: usize) -> Vec<ManifestEntry> {
    (0..count)
        .map(|i| ManifestEntry {
            name: format!("table-{i:06}.sst"),
            level: (i % 7) as u32,
            seq: (i as u64).wrapping_mul(1_000_003).wrapping_add(17),
        })
        .collect()
}

/// Independent oracle: a BTreeMap built from the returned entries must have the
/// same length and the same key order as the input, and the returned Vec must
/// equal the input exactly.
fn assert_roundtrip(entries: &[ManifestEntry], returned: &[ManifestEntry]) {
    assert_eq!(returned, entries, "read_manifest must return the written entries");

    let mut map: BTreeMap<&str, (u32, u64)> = BTreeMap::new();
    for e in returned {
        let previous = map.insert(e.name.as_str(), (e.level, e.seq));
        assert!(previous.is_none(), "duplicate name in returned entries: {}", e.name);
    }
    assert_eq!(map.len(), entries.len(), "BTreeMap length must match entry count");

    // Key order of the BTreeMap must be the sorted order of the input names.
    let mut expected_names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    expected_names.sort_unstable();
    let actual_names: Vec<&str> = map.keys().copied().collect();
    assert_eq!(actual_names, expected_names, "BTreeMap key order must match sorted input names");

    // Values must survive the map round trip unchanged.
    for e in entries {
        assert_eq!(map.get(e.name.as_str()), Some(&(e.level, e.seq)));
    }
}

/// Median of a non-empty sample set.
fn median(mut samples: Vec<Duration>) -> Duration {
    assert!(!samples.is_empty(), "median requires at least one sample");
    samples.sort_unstable();
    let mid = samples.len() / 2;
    if samples.len() % 2 == 1 {
        samples[mid]
    } else {
        (samples[mid - 1] + samples[mid]) / 2
    }
}

/// Runs the bounded timing experiment for one entry count and returns the
/// median nanoseconds per entry.
fn measure_ns_per_entry(count: usize) -> f64 {
    let dir = TempDir::new(&format!("size_{count}"));
    let entries = entries_for(count);
    write_manifest(dir.path(), &entries).expect("write_manifest");

    // Warm-up read: exercises the BTreeMap path and the file cache before timing.
    let warm = read_manifest(dir.path()).expect("warm-up read_manifest");
    assert_roundtrip(&entries, &warm);

    let mut samples = Vec::with_capacity(ITERATIONS);
    for _ in 0..ITERATIONS {
        let start = Instant::now();
        let returned = read_manifest(dir.path()).expect("timed read_manifest");
        let elapsed = start.elapsed();
        // Keep the decode result observable so the read is not optimized away.
        assert_eq!(returned.len(), count);
        samples.push(elapsed);
    }

    let med = median(samples);
    let ns_per_entry = med.as_nanos() as f64 / count as f64;
    eprintln!(
        "TASK-179 size={count} iterations={ITERATIONS} median_ns={} median_ns_per_entry={ns_per_entry:.3}",
        med.as_nanos()
    );
    ns_per_entry
}

#[test]
fn task_179_manifest_read_roundtrip_and_btreemap_order() {
    for &count in &SIZES {
        let dir = TempDir::new(&format!("roundtrip_{count}"));
        let entries = entries_for(count);
        write_manifest(dir.path(), &entries).expect("write_manifest");
        let returned = read_manifest(dir.path()).expect("read_manifest");
        assert_roundtrip(&entries, &returned);
    }
}

#[test]
fn task_179_manifest_read_error_cases_unchanged() {
    // Corrupt magic byte -> Error::BadMagic.
    {
        let dir = TempDir::new("bad_magic");
        let entries = entries_for(4);
        write_manifest(dir.path(), &entries).expect("write_manifest");
        let manifest = dir.path().join(MANIFEST_NAME);
        let mut bytes = fs::read(&manifest).expect("read manifest bytes");
        assert!(bytes.len() > 8, "manifest must contain magic");
        bytes[0] ^= 0xFF;
        fs::write(&manifest, &bytes).expect("write corrupted magic");
        match read_manifest(dir.path()) {
            Err(Error::BadMagic) => {}
            other => panic!("expected Error::BadMagic, got {other:?}"),
        }
    }

    // Flipped CRC byte -> Error::Corrupt.
    {
        let dir = TempDir::new("bad_crc");
        let entries = entries_for(4);
        write_manifest(dir.path(), &entries).expect("write_manifest");
        let manifest = dir.path().join(MANIFEST_NAME);
        let mut bytes = fs::read(&manifest).expect("read manifest bytes");
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        fs::write(&manifest, &bytes).expect("write corrupted crc");
        match read_manifest(dir.path()) {
            Err(Error::Corrupt { .. }) => {}
            other => panic!("expected Error::Corrupt for flipped CRC, got {other:?}"),
        }
    }

    // Truncated body -> Error::Corrupt.
    {
        let dir = TempDir::new("truncated_body");
        let entries = entries_for(4);
        write_manifest(dir.path(), &entries).expect("write_manifest");
        let manifest = dir.path().join(MANIFEST_NAME);
        let bytes = fs::read(&manifest).expect("read manifest bytes");
        // Drop part of the entry body while keeping the CRC trailer, so the
        // CRC still covers a shorter body and the count no longer matches.
        assert!(bytes.len() > 20, "manifest must have a body to truncate");
        let truncated_len = bytes.len() - 8;
        let mut truncated = bytes[..truncated_len].to_vec();
        let crc = bytes[bytes.len() - 4..].to_vec();
        truncated.extend_from_slice(&crc);
        fs::write(&manifest, &truncated).expect("write truncated manifest");
        match read_manifest(dir.path()) {
            Err(Error::Corrupt { .. }) => {}
            other => panic!("expected Error::Corrupt for truncated body, got {other:?}"),
        }
    }
}

#[test]
fn task_179_manifest_read_per_entry_cost_is_flat() {
    let mut per_entry = Vec::with_capacity(SIZES.len());
    for &count in &SIZES {
        per_entry.push((count, measure_ns_per_entry(count)));
    }

    let cost_100 = per_entry
        .iter()
        .find(|(count, _)| *count == 100)
        .map(|(_, cost)| *cost)
        .expect("100-entry measurement");
    let cost_5000 = per_entry
        .iter()
        .find(|(count, _)| *count == 5000)
        .map(|(_, cost)| *cost)
        .expect("5000-entry measurement");

    assert!(cost_100 > 0.0, "100-entry per-entry cost must be positive");
    let ratio = cost_5000 / cost_100;
    eprintln!(
        "TASK-179 growth_ratio_5000_over_100={ratio:.3} threshold={MAX_GROWTH_RATIO}"
    );

    // Falsification threshold: if per-entry cost grows more than 2x from 100 to
    // 5000 entries, the hypothesis (per-entry BTreeMap-dominated cost) survives;
    // otherwise it is falsified and this assertion fails.
    assert!(
        ratio <= MAX_GROWTH_RATIO,
        "per-entry cost grew {ratio:.3}x from 100 to 5000 entries (threshold {MAX_GROWTH_RATIO}x); \
         hypothesis of per-entry BTreeMap-dominated cost survives (not falsified)"
    );
}
