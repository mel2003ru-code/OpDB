//! TASK-139: falsifiable hypothesis on `merge_tables` cost.
//!
//! Hypothesis: `merge_tables` cost is dominated by per-entry `Vec` allocation
//! and repeated full-table iteration, so it scales with total input entries
//! rather than with key comparison count. Falsified if disjoint-range shapes
//! are not measurably cheaper per entry than overlap-heavy shapes at equal
//! total input entries (difference > 2x tracking comparison count).
//!
//! Research only: no public API change, no optimization, no format change.

use opdb_core::lsm::compaction::merge_tables;
use opdb_core::lsm::sstable::{write_sstable, SsTable};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const REPETITIONS: usize = 5;
const WARMUP: usize = 1;

/// Deterministic xorshift64* generator (fixed seeds, no external crates).
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }
}

/// A temporary directory removed on drop.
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
        path.push(format!(
            "opdb-task139-{}-{}-{}",
            tag,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        TempDir { path }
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

/// One table's entries: sorted, unique keys, optional values (None = tombstone).
type Entries = Vec<(Vec<u8>, Option<Vec<u8>>)>;

fn key_of(i: u64) -> Vec<u8> {
    format!("k{:012}", i).into_bytes()
}

fn value_of(table: usize, i: u64) -> Vec<u8> {
    format!("v{}-{:012}", table, i).into_bytes()
}

/// Writes `entries` to `path` and opens it, returning the opened table.
fn build_table(path: &Path, entries: &Entries) -> SsTable {
    write_sstable(path, entries).expect("write_sstable");
    SsTable::open(path).expect("SsTable::open")
}

/// Independent oracle: newest table wins, tombstones dropped, keys ascending.
///
/// Tracks the highest table index that supplied each key explicitly rather
/// than relying on insertion order, so the newest-wins rule is checked from
/// first principles.
fn oracle(tables: &[&SsTable]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut winners: BTreeMap<Vec<u8>, (usize, Option<Vec<u8>>)> = BTreeMap::new();
    for (idx, table) in tables.iter().enumerate() {
        for (k, v) in table.iter_all().expect("iter_all") {
            winners.insert(k, (idx, v));
        }
    }
    winners
        .into_iter()
        .filter_map(|(k, (_, v))| v.map(|v| (k, v)))
        .collect()
}

/// Structural invariants of `merge_tables` output plus oracle equality.
fn check_invariants(tables: &[&SsTable], out: &[(Vec<u8>, Vec<u8>)]) {
    for w in out.windows(2) {
        assert!(w[0].0 < w[1].0, "keys must be strictly ascending");
    }
    let expected = oracle(tables);
    assert_eq!(out, expected.as_slice(), "merge_tables must match BTreeMap oracle");
}

fn total_input_entries(tables: &[&SsTable]) -> usize {
    tables.iter().map(|t| t.len() as usize).sum()
}

fn median(mut samples: Vec<Duration>) -> Duration {
    samples.sort();
    samples[samples.len() / 2]
}

struct ShapeResult {
    name: &'static str,
    tables: usize,
    input_entries: usize,
    output_entries: usize,
    median: Duration,
}

impl ShapeResult {
    fn ns_per_input_entry(&self) -> f64 {
        if self.input_entries == 0 {
            return 0.0;
        }
        self.median.as_nanos() as f64 / self.input_entries as f64
    }

    fn output_ratio(&self) -> f64 {
        if self.input_entries == 0 {
            return 0.0;
        }
        self.output_entries as f64 / self.input_entries as f64
    }
}

/// Builds tables from `entries_per_table`, opens them, and measures
/// `merge_tables` over one warm-up plus `REPETITIONS` timed runs.
fn measure_shape(
    dir: &TempDir,
    name: &'static str,
    entries_per_table: &[Entries],
) -> ShapeResult {
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut tables: Vec<SsTable> = Vec::new();
    for (i, entries) in entries_per_table.iter().enumerate() {
        let path = dir.path().join(format!("{}-{}.sst", name, i));
        let table = build_table(&path, entries);
        paths.push(path);
        tables.push(table);
    }
    let refs: Vec<&SsTable> = tables.iter().collect();
    let input_entries = total_input_entries(&refs);

    // Warm-up run (also validates invariants).
    for _ in 0..WARMUP {
        let out = merge_tables(&refs).expect("merge_tables");
        check_invariants(&refs, &out);
    }

    let mut samples: Vec<Duration> = Vec::with_capacity(REPETITIONS);
    let mut output_entries = 0usize;
    for _ in 0..REPETITIONS {
        let start = Instant::now();
        let out = merge_tables(&refs).expect("merge_tables");
        let elapsed = start.elapsed();
        output_entries = out.len();
        check_invariants(&refs, &out);
        samples.push(elapsed);
    }

    ShapeResult {
        name,
        tables: refs.len(),
        input_entries,
        output_entries,
        median: median(samples),
    }
}

/// Shape (a): disjoint key ranges across `n` tables, equal size each.
fn shape_disjoint(n: usize, per_table: u64) -> Vec<Entries> {
    let mut out = Vec::with_capacity(n);
    for t in 0..n {
        let base = t as u64 * per_table;
        let mut entries = Vec::with_capacity(per_table as usize);
        for i in 0..per_table {
            let k = base + i;
            entries.push((key_of(k), Some(value_of(t, k))));
        }
        out.push(entries);
    }
    out
}

/// Shape (b): fully overlapping identical key sets across `n` tables.
fn shape_overlap(n: usize, per_table: u64) -> Vec<Entries> {
    let mut out = Vec::with_capacity(n);
    for t in 0..n {
        let mut entries = Vec::with_capacity(per_table as usize);
        for i in 0..per_table {
            entries.push((key_of(i), Some(value_of(t, i))));
        }
        out.push(entries);
    }
    out
}

/// Shape (c): interleaved keys with tombstones, fixed seed.
///
/// Keys are drawn from a fixed-size key space of `per_table * n` keys, so
/// each table holds exactly `per_table` unique keys (no duplicates within a
/// table) and the total input entry count is predictable.
fn shape_interleaved_tombstones(n: usize, per_table: u64, seed: u64) -> Vec<Entries> {
    let mut rng = Rng::new(seed);
    let space = per_table * n as u64;
    let mut out = Vec::with_capacity(n);
    for t in 0..n {
        let mut keys: Vec<u64> = Vec::with_capacity(per_table as usize);
        // Interleaved: stride by n, offset by table index, with jitter.
        for i in 0..per_table {
            let base = i * n as u64 + t as u64;
            let jitter = rng.below(n as u64);
            keys.push((base + jitter) % space);
        }
        keys.sort_unstable();
        keys.dedup();
        // Top up to exactly `per_table` unique keys from the same key space.
        let mut next = 0u64;
        while (keys.len() as u64) < per_table {
            let candidate = next % space;
            next += 1;
            if keys.binary_search(&candidate).is_err() {
                keys.push(candidate);
                keys.sort_unstable();
            }
        }
        let mut entries = Vec::with_capacity(keys.len());
        for k in keys {
            let tombstone = rng.below(4) == 0;
            let v = if tombstone {
                None
            } else {
                Some(value_of(t, k))
            };
            entries.push((key_of(k), v));
        }
        out.push(entries);
    }
    // Guard against a seed that yields no tombstones at all: force the first
    // entry of the first table to be a tombstone so the shape always exercises
    // tombstone dropping deterministically.
    let rng_tombstones = out
        .iter()
        .flat_map(|entries| entries.iter())
        .filter(|(_, v)| v.is_none())
        .count();
    if let Some(first) = out.first_mut().and_then(|entries| entries.first_mut()) {
        first.1 = None;
    }
    let total_tombstones = out
        .iter()
        .flat_map(|entries| entries.iter())
        .filter(|(_, v)| v.is_none())
        .count();
    println!(
        "interleaved_tombstones seed {:#x}: rng_tombstones={} total_tombstones={}",
        seed, rng_tombstones, total_tombstones
    );
    out
}

/// Shape (d): one empty table plus one large table.
fn shape_empty_plus_large(large: u64) -> Vec<Entries> {
    let mut entries = Vec::with_capacity(large as usize);
    for i in 0..large {
        entries.push((key_of(i), Some(value_of(0, i))));
    }
    vec![Vec::new(), entries]
}

#[test]
fn task_139_merge_cost_hypothesis() {
    let dir = TempDir::new("merge-cost");

    // Fixed sizes: 2-8 tables, 1,000-20,000 entries per table.
    let disjoint = measure_shape(&dir, "disjoint", &shape_disjoint(4, 5_000));
    let overlap = measure_shape(&dir, "overlap", &shape_overlap(4, 5_000));
    let interleaved = measure_shape(
        &dir,
        "interleaved_tombstones",
        &shape_interleaved_tombstones(4, 5_000, 0x5EED_1390),
    );
    let empty_large = measure_shape(&dir, "empty_plus_large", &shape_empty_plus_large(20_000));

    // Additional table-count sweep for the disjoint shape (2 and 8 tables).
    let disjoint_2 = measure_shape(&dir, "disjoint_2", &shape_disjoint(2, 5_000));
    let disjoint_8 = measure_shape(&dir, "disjoint_8", &shape_disjoint(8, 2_500));

    let results = [
        &disjoint,
        &overlap,
        &interleaved,
        &empty_large,
        &disjoint_2,
        &disjoint_8,
    ];

    println!("TASK-139 merge_tables cost experiment (median of {} runs, {} warm-up)", REPETITIONS, WARMUP);
    println!("{:<24} {:>6} {:>10} {:>10} {:>12} {:>14} {:>10}", "shape", "tables", "input", "output", "median_us", "ns/input_entry", "out/in");
    for r in results {
        println!(
            "{:<24} {:>6} {:>10} {:>10} {:>12.1} {:>14.1} {:>10.3}",
            r.name,
            r.tables,
            r.input_entries,
            r.output_entries,
            r.median.as_secs_f64() * 1e6,
            r.ns_per_input_entry(),
            r.output_ratio()
        );
    }

    // Structural invariants already asserted per shape inside measure_shape.
    // Output ratios confirm tombstone and duplicate handling.
    assert_eq!(disjoint.output_entries, disjoint.input_entries, "disjoint: no duplicates or tombstones");
    assert_eq!(overlap.output_entries, 5_000, "overlap: newest table wins, one entry per key");
    assert_eq!(interleaved.input_entries, 20_000, "interleaved: predictable input entry count");
    assert!(interleaved.output_entries <= interleaved.input_entries, "interleaved: tombstones dropped");
    assert!(interleaved.output_entries < interleaved.input_entries, "interleaved: at least one tombstone dropped");
    assert_eq!(empty_large.output_entries, 20_000, "empty table contributes nothing");

    // Hypothesis comparison at equal total input entries (20,000 each):
    // disjoint vs overlap. Hypothesis predicts comparable per-entry cost
    // (small constant difference); falsified if difference exceeds 2x.
    let d = disjoint.ns_per_input_entry();
    let o = overlap.ns_per_input_entry();
    let ratio = if d > 0.0 { o / d } else { f64::INFINITY };
    println!("disjoint vs overlap ns/input_entry ratio (overlap/disjoint): {:.3}", ratio);
    assert!(ratio.is_finite(), "timing ratio must be finite");
    let verdict = if ratio > 2.0 { "falsified" } else { "supported" };
    println!("TASK-139 hypothesis verdict: {}", verdict);

    // Second falsification criterion: measured time scales with comparison
    // count rather than total entries. Compare disjoint_2 (2 tables, 10,000
    // input entries) against disjoint_8 (8 tables, 20,000 input entries):
    // both have zero key comparisons (disjoint ranges), so per-entry cost
    // should be comparable if the hypothesis holds.
    let d2 = disjoint_2.ns_per_input_entry();
    let d8 = disjoint_8.ns_per_input_entry();
    let table_ratio = if d2 > 0.0 { d8 / d2 } else { f64::INFINITY };
    println!(
        "disjoint_2 vs disjoint_8 ns/input_entry ratio (8/2 tables): {:.3}",
        table_ratio
    );
    assert!(table_ratio.is_finite(), "table-count timing ratio must be finite");
    let scaling_verdict = if table_ratio > 2.0 { "falsified" } else { "supported" };
    println!("TASK-139 comparison-count scaling verdict: {}", scaling_verdict);

    // Failure cases: empty slice, single table, only tombstones, duplicates across all tables.
    let empty_slice: Vec<&SsTable> = Vec::new();
    let out = merge_tables(&empty_slice).expect("empty slice");
    assert!(out.is_empty(), "empty slice yields empty output");

    let single_entries: Entries = (0..1_000u64)
        .map(|i| (key_of(i), Some(value_of(0, i))))
        .collect();
    let single_path = dir.path().join("single.sst");
    let single = build_table(&single_path, &single_entries);
    let single_refs = [&single];
    let out = merge_tables(&single_refs).expect("single table");
    check_invariants(&single_refs, &out);
    assert_eq!(out.len(), 1_000, "single table passes through");

    let tomb_entries: Entries = (0..1_000u64).map(|i| (key_of(i), None)).collect();
    let tomb_path = dir.path().join("tombstones.sst");
    let tomb = build_table(&tomb_path, &tomb_entries);
    let tomb_refs = [&tomb];
    let out = merge_tables(&tomb_refs).expect("only tombstones");
    check_invariants(&tomb_refs, &out);
    assert!(out.is_empty(), "only tombstones yields empty output");

    let dup_a: Entries = (0..1_000u64)
        .map(|i| (key_of(i), Some(value_of(0, i))))
        .collect();
    let dup_b: Entries = (0..1_000u64)
        .map(|i| (key_of(i), Some(value_of(1, i))))
        .collect();
    let dup_c: Entries = (0..1_000u64)
        .map(|i| (key_of(i), Some(value_of(2, i))))
        .collect();
    let dup_a_path = dir.path().join("dup_a.sst");
    let dup_b_path = dir.path().join("dup_b.sst");
    let dup_c_path = dir.path().join("dup_c.sst");
    let dup_a_t = build_table(&dup_a_path, &dup_a);
    let dup_b_t = build_table(&dup_b_path, &dup_b);
    let dup_c_t = build_table(&dup_c_path, &dup_c);
    let dup_refs = [&dup_a_t, &dup_b_t, &dup_c_t];
    let out = merge_tables(&dup_refs).expect("duplicates across all tables");
    check_invariants(&dup_refs, &out);
    assert_eq!(out.len(), 1_000, "duplicates collapse to one entry per key");
    assert_eq!(out[0].1, value_of(2, 0), "newest table wins on duplicate keys");

    println!("TASK-139 failure cases: empty slice, single table, only tombstones, duplicates across all tables — all passed");
}
