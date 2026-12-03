//! Same-process native Rust timings for the TASK-082 SQLite comparison.
//! Rows and query order are supplied by an independent Python generator.
use opdb_core::btree_persistent::{Mutation, PersistentBTree};
use std::fs;
use std::path::Path;
use std::time::Instant;

type Row = (Vec<u8>, Vec<u8>);
fn take<'a>(input: &'a [u8], at: &mut usize, n: usize) -> &'a [u8] {
    let end = at.checked_add(n).expect("length overflow");
    let slice = input.get(*at..end).expect("truncated test input");
    *at = end;
    slice
}
fn number(input: &[u8], at: &mut usize) -> usize {
    u32::from_le_bytes(take(input, at, 4).try_into().unwrap()) as usize
}
fn read_rows(path: &Path) -> Vec<Row> {
    let input = fs::read(path).unwrap();
    let mut at = 0;
    let count = number(&input, &mut at);
    let mut result = Vec::with_capacity(count);
    for _ in 0..count {
        let klen = number(&input, &mut at);
        let vlen = number(&input, &mut at);
        result.push((take(&input, &mut at, klen).to_vec(),
                     take(&input, &mut at, vlen).to_vec()));
    }
    assert_eq!(at, input.len());
    result
}
fn read_queries(path: &Path) -> Vec<usize> {
    let input = fs::read(path).unwrap();
    let mut at = 0;
    let count = number(&input, &mut at);
    let result: Vec<_> = (0..count).map(|_| number(&input, &mut at)).collect();
    assert_eq!(at, input.len());
    result
}
fn hash_pair(digest: &mut u64, key: &[u8], value: &[u8]) {
    const PRIME: u64 = 0x100000001B3;
    let klen = (key.len() as u32).to_le_bytes();
    let vlen = (value.len() as u32).to_le_bytes();
    for byte in klen.iter().chain(key.iter()).chain(vlen.iter()).chain(value.iter())
    {
        *digest = (*digest ^ u64::from(*byte)).wrapping_mul(PRIME);
    }
}
fn digest_rows(rows: &[Row]) -> String {
    let mut digest = 0xCBF29CE484222325u64;
    for (key, value) in rows { hash_pair(&mut digest, key, value); }
    format!("{digest:016x}")
}
fn pctl(samples: &[u128], pct: usize) -> u128 {
    if samples.is_empty() { return 0; }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    sorted[((sorted.len() * pct + 99) / 100).saturating_sub(1).min(sorted.len()-1)]
}
fn key(i: usize) -> Vec<u8> { u32::try_from(i).unwrap().to_be_bytes().to_vec() }

fn main() {
    let args: Vec<_> = std::env::args().collect();
    assert_eq!(args.len(), 7, "mode rows queries pages manifest batch_size");
    let mode = args[1].as_str();
    assert!(matches!(mode, "write" | "point_read" | "range_scan" | "replace"));
    let rows = read_rows(Path::new(&args[2]));
    let queries = if mode == "replace" { Vec::new() } else { read_queries(Path::new(&args[3])) };
    let batch_size: usize = args[6].parse().unwrap();
    assert!(batch_size >= 1 && !rows.is_empty());
    assert!(rows.windows(2).all(|p| p[0].0 < p[1].0));
    let mut tree = PersistentBTree::create(&args[4], &args[5]).unwrap();
    let mut latencies = Vec::new();
    let mut result = Vec::new();
    if mode == "replace" {
        let replacements = read_rows(Path::new(&args[3]));
        assert_eq!(replacements.len(), 20);
        let ops: Vec<_> = rows.iter().map(|(k,v)| Mutation::Put(k.clone(),v.clone())).collect();
        tree.batch(&ops).unwrap();
        drop(tree);
        let mut opened = PersistentBTree::open(&args[4], &args[5]).unwrap();
        assert_eq!(opened.entries().unwrap(), rows);
        let initial_generation = opened.generation();
        let mut page_counts = Vec::new();
        for (k,v) in replacements {
            let previous = fs::metadata(&args[4]).unwrap().len();
            let ops = [Mutation::Put(k,v)];
            let start = Instant::now();
            assert_eq!(opened.batch(&ops).unwrap(), rows.len());
            latencies.push(start.elapsed().as_nanos());
            let bytes = fs::metadata(&args[4]).unwrap().len() - previous;
            assert_eq!(bytes % 4096, 0);
            page_counts.push(bytes / 4096);
        }
        assert_eq!(opened.generation(), initial_generation + 20);
        drop(opened);
        let mut reopened = PersistentBTree::open(&args[4], &args[5]).unwrap();
        assert_eq!(reopened.generation(), initial_generation + 20);
        result = reopened.entries().unwrap();
        assert_eq!(result.len(), rows.len());
        let total: u128 = latencies.iter().sum();
        println!(
            "{{\"elapsed_ns\":{total},\"digest\":\"{}\",\"count\":{},\"p95_ns\":{},\"p99_ns\":{},\"samples\":{},\"raw_call_ns\":{:?},\"pages_appended\":{:?}}}",
            digest_rows(&result), result.len(), pctl(&latencies,95),
            pctl(&latencies,99), latencies.len(), latencies, page_counts
        );
        return;
    }
    if mode == "write" {
        for batch in rows.chunks(batch_size) {
            let ops: Vec<_> = batch.iter().map(|(k, v)| Mutation::Put(k.clone(), v.clone())).collect();
            let start = Instant::now();
            tree.batch(&ops).unwrap();
            latencies.push(start.elapsed().as_nanos());
        }
        drop(tree);
        let mut opened = PersistentBTree::open(&args[4], &args[5]).unwrap();
        result = opened.entries().unwrap();
        assert_eq!(result, rows, "reopen/mutation data mismatch");
    } else {
        let ops: Vec<_> = rows.iter().map(|(k, v)| Mutation::Put(k.clone(), v.clone())).collect();
        tree.batch(&ops).unwrap();
        drop(tree);
        let mut opened = PersistentBTree::open(&args[4], &args[5]).unwrap();
        assert_eq!(opened.entries().unwrap(), rows);
        for &idx in &queries {
            let start = Instant::now();
            if mode == "point_read" {
                let key = key(idx);
                if let Some(value) = opened.get(&key).unwrap() {
                    result.push((key, value));
                }
            } else {
                let low = idx % rows.len();
                let high = (low + 7).min(rows.len() - 1);
                result.extend(opened.range(Some(&key(low)), Some(&key(high))).unwrap());
            }
            latencies.push(start.elapsed().as_nanos());
        }
    }
    let total: u128 = latencies.iter().sum();
    println!(
        "{{\"elapsed_ns\":{total},\"digest\":\"{}\",\"count\":{},\"p95_ns\":{},\"p99_ns\":{},\"samples\":{}}}",
        digest_rows(&result), result.len(), pctl(&latencies,95),
        pctl(&latencies,99), latencies.len()
    );
}
