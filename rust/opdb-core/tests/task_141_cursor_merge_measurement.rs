//! Corrective TASK-141 measurement: streaming cursor merge vs BTreeMap baseline.
//!
//! Reproduces the two missing assertions from review comment 7995749509 on
//! PR #351: the cursor merge must use strictly less peak heap than a BTreeMap
//! fold of the same tables, and wall time must not regress by more than 10%.
//! A counting global allocator measures live heap precisely and repeatedly.

use opdb_core::lsm::compaction::merge_tables;
use opdb_core::lsm::sstable::{write_sstable, SsTable};
use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

struct CountingAlloc;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn note_alloc(size: usize) {
    let live = LIVE.fetch_add(size, Ordering::SeqCst) + size;
    let mut peak = PEAK.load(Ordering::SeqCst);
    while live > peak {
        match PEAK.compare_exchange(peak, live, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => break,
            Err(actual) => peak = actual,
        }
    }
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            note_alloc(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::SeqCst);
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            note_alloc(layout.size());
        }
        ptr
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new_ptr = unsafe { System.realloc(ptr, layout, new_size) };
        if !new_ptr.is_null() {
            if new_size >= layout.size() {
                note_alloc(new_size - layout.size());
            } else {
                LIVE.fetch_sub(layout.size() - new_size, Ordering::SeqCst);
            }
        }
        new_ptr
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "opdb-task141-corrective-{}-{}-{}",
            tag,
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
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

fn build_tables(dir: &Path, tables: usize, keys: usize) -> Vec<SsTable> {
    let mut paths = Vec::with_capacity(tables);
    for table in 0..tables {
        let entries: Vec<(Vec<u8>, Option<Vec<u8>>)> = (0..keys)
            .map(|i| {
                let key = format!("key-{:08}", i).into_bytes();
                let value = format!("value-{}-{:08}", table, i).into_bytes();
                (key, Some(value))
            })
            .collect();
        let path = dir.join(format!("sst-{:03}.sst", table));
        write_sstable(&path, &entries).unwrap();
        paths.push(path);
    }
    paths
        .iter()
        .map(|path| SsTable::open(path).unwrap())
        .collect()
}

/// Independent reference: the old BTreeMap fold using iter_all().
fn baseline_merge(tables: &[&SsTable]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut merged: BTreeMap<Vec<u8>, Option<Vec<u8>>> = BTreeMap::new();
    for table in tables {
        for (key, value) in table.iter_all().unwrap() {
            merged.insert(key, value);
        }
    }
    merged
        .into_iter()
        .filter_map(|(key, value)| value.map(|value| (key, value)))
        .collect()
}

fn measure<R>(f: impl FnOnce() -> R) -> (R, usize, Duration) {
    let base = LIVE.load(Ordering::SeqCst);
    PEAK.store(base, Ordering::SeqCst);
    let start = Instant::now();
    let value = f();
    let elapsed = start.elapsed();
    let peak = PEAK.load(Ordering::SeqCst).saturating_sub(base);
    (value, peak, elapsed)
}

fn median_time(mut values: Vec<Duration>) -> Duration {
    values.sort();
    values[values.len() / 2]
}

fn median_usize(mut values: Vec<usize>) -> usize {
    values.sort();
    values[values.len() / 2]
}

#[test]
fn cursor_merge_has_lower_peak_heap_and_no_time_regression() {
    const TABLES: usize = 8;
    const KEYS: usize = 20_000;
    const RUNS: usize = 3;

    let dir = TempDir::new("measure");
    let tables = build_tables(dir.path(), TABLES, KEYS);
    let refs: Vec<&SsTable> = tables.iter().collect();

    let expected = baseline_merge(&refs);
    let got = merge_tables(&refs).unwrap();
    assert_eq!(got, expected, "cursor merge must match BTreeMap baseline");
    assert!(got.windows(2).all(|w| w[0].0 < w[1].0));
    drop(got);

    // Warm up both paths before measured repetitions.
    let _ = baseline_merge(&refs);
    let _ = merge_tables(&refs).unwrap();

    let mut base_peaks = Vec::with_capacity(RUNS);
    let mut cursor_peaks = Vec::with_capacity(RUNS);
    let mut base_times = Vec::with_capacity(RUNS);
    let mut cursor_times = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let (base_out, base_peak, base_time) = measure(|| baseline_merge(&refs));
        drop(base_out);
        let (cursor_out, cursor_peak, cursor_time) =
            measure(|| merge_tables(&refs).unwrap());
        assert_eq!(cursor_out, expected);
        drop(cursor_out);
        base_peaks.push(base_peak);
        cursor_peaks.push(cursor_peak);
        base_times.push(base_time);
        cursor_times.push(cursor_time);
    }

    let base_peak = median_usize(base_peaks);
    let cursor_peak = median_usize(cursor_peaks);
    let base_time = median_time(base_times);
    let cursor_time = median_time(cursor_times);
    eprintln!(
        "TASK-141 corrective measurement: tables={TABLES} keys={KEYS} runs={RUNS} \
         baseline_peak_bytes={base_peak} cursor_peak_bytes={cursor_peak} \
         baseline_time_ns={} cursor_time_ns={}",
        base_time.as_nanos(),
        cursor_time.as_nanos()
    );
    assert!(
        cursor_peak < base_peak,
        "cursor merge peak heap {cursor_peak} must be strictly lower than BTreeMap baseline {base_peak}"
    );
    assert!(
        cursor_time.as_nanos() * 100 <= base_time.as_nanos() * 110,
        "cursor merge time {:?} must not regress by more than 10% vs baseline {:?}",
        cursor_time,
        base_time
    );
}
