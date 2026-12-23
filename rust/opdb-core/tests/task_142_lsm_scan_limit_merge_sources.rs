//! TASK-142: `Db::scan_limit` merges memtable and SSTable sources without
//! rescanning every source per emitted key.
//!
//! The oracle is an independent model built from the same public operations
//! (put/delete/flush) and cross-checked against `scan_all`, which materializes
//! every source. All assertions go through public `Db` APIs only.

use opdb_core::lsm::db::Db;
use opdb_core::lsm::SyncPolicy;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

static NEXT: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "opdb-task142-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Independent in-memory model of the newest-wins semantics.
#[derive(Default)]
struct Model {
    map: BTreeMap<Vec<u8>, Option<Vec<u8>>>,
}

impl Model {
    fn put(&mut self, key: &[u8], value: &[u8]) {
        self.map.insert(key.to_vec(), Some(value.to_vec()));
    }

    fn delete(&mut self, key: &[u8]) {
        self.map.insert(key.to_vec(), None);
    }

    fn scan(&self, prefix: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
        self.map
            .iter()
            .filter(|(k, _)| k.starts_with(prefix))
            .filter_map(|(k, v)| v.as_ref().map(|v| (k.clone(), v.clone())))
            .collect()
    }
}

fn key(prefix: &str, n: usize) -> Vec<u8> {
    format!("{prefix}{n:05}").into_bytes()
}

fn value(tag: &str, n: usize) -> Vec<u8> {
    format!("{tag}-{n}").into_bytes()
}

/// Checks every invariant required by the task for one prefix/limit pair.
fn check(db: &Db, model: &Model, prefix: &[u8], limit: usize) {
    let got = db.scan_limit(prefix, limit).unwrap();
    let all = db.scan_all(prefix).unwrap();
    let expected_all = model.scan(prefix);
    assert_eq!(all, expected_all, "scan_all disagrees with the model for prefix {prefix:?}");
    let expected: Vec<_> = all.iter().take(limit).cloned().collect();
    assert_eq!(got, expected, "scan_limit({prefix:?}, {limit}) must be the first {limit} live entries");
    assert!(got.len() <= limit, "limit {limit} exceeded");
    // Strictly increasing keys, all inside the prefix.
    for pair in got.windows(2) {
        assert!(pair[0].0 < pair[1].0, "keys must be strictly increasing");
    }
    for (k, _) in &got {
        assert!(k.starts_with(prefix), "key {k:?} does not start with {prefix:?}");
    }
}

#[test]
fn scan_limit_matches_scan_all_across_overlapping_tables_and_memtable() {
    let dir = TempDir::new("overlap");
    let mut db = Db::open(&dir.0, SyncPolicy::Never).unwrap();
    db.set_compaction_trigger(None);
    let mut model = Model::default();

    // Four flushed SSTables with overlapping prefixes.
    for table in 0..4usize {
        for n in 0..40usize {
            let k = key("p/", n);
            let v = value(&format!("t{table}"), n);
            db.put(&k, &v).unwrap();
            model.put(&k, &v);
        }
        // A second prefix that only some tables touch.
        if table % 2 == 0 {
            for n in 0..10usize {
                let k = key("q/", n);
                let v = value(&format!("q{table}"), n);
                db.put(&k, &v).unwrap();
                model.put(&k, &v);
            }
        }
        db.flush().unwrap();
    }
    assert_eq!(db.table_count(), 4, "expected four flushed SSTables");

    // Memtable overlay: overwrites, new keys and tombstones.
    for n in (0..40usize).step_by(7) {
        let k = key("p/", n);
        let v = value("mem", n);
        db.put(&k, &v).unwrap();
        model.put(&k, &v);
    }
    for n in [3usize, 11, 19, 27] {
        let k = key("p/", n);
        db.delete(&k).unwrap();
        model.delete(&k);
    }
    for n in 100..110usize {
        let k = key("p/", n);
        let v = value("memnew", n);
        db.put(&k, &v).unwrap();
        model.put(&k, &v);
    }

    let all = db.scan_all(b"p/").unwrap();
    let total = all.len();
    for limit in [0usize, 1, 2, 5, total, total + 1] {
        check(&db, &model, b"p/", limit);
    }
    // Prefixes with fewer or no rows, and the empty prefix.
    for limit in [0usize, 1, 3, 100] {
        check(&db, &model, b"q/", limit);
        check(&db, &model, b"zzz/", limit);
        check(&db, &model, b"", limit);
    }
    db.close().unwrap();
}

#[test]
fn tombstones_do_not_consume_limit_slots_and_newer_values_win() {
    let dir = TempDir::new("tombstone");
    let mut db = Db::open(&dir.0, SyncPolicy::Never).unwrap();
    db.set_compaction_trigger(None);
    let mut model = Model::default();

    // Oldest table: keys 0..10.
    for n in 0..10usize {
        let k = key("k/", n);
        let v = value("old", n);
        db.put(&k, &v).unwrap();
        model.put(&k, &v);
    }
    db.flush().unwrap();

    // Newer table: overwrite 0..3, delete 4 and 5.
    for n in 0..3usize {
        let k = key("k/", n);
        let v = value("newer", n);
        db.put(&k, &v).unwrap();
        model.put(&k, &v);
    }
    for n in [4usize, 5] {
        let k = key("k/", n);
        db.delete(&k).unwrap();
        model.delete(&k);
    }
    db.flush().unwrap();

    // Newest table: delete 6, overwrite 7.
    let k6 = key("k/", 6);
    db.delete(&k6).unwrap();
    model.delete(&k6);
    let k7 = key("k/", 7);
    let v7 = value("newest", 7);
    db.put(&k7, &v7).unwrap();
    model.put(&k7, &v7);
    db.flush().unwrap();

    // Memtable: delete 8, overwrite 9, add 10.
    let k8 = key("k/", 8);
    db.delete(&k8).unwrap();
    model.delete(&k8);
    let k9 = key("k/", 9);
    let v9 = value("mem", 9);
    db.put(&k9, &v9).unwrap();
    model.put(&k9, &v9);
    let k10 = key("k/", 10);
    let v10 = value("mem", 10);
    db.put(&k10, &v10).unwrap();
    model.put(&k10, &v10);

    assert_eq!(db.table_count(), 3);

    // Live keys are 0,1,2,3,7,9,10: seven entries, tombstones excluded.
    let all = db.scan_all(b"k/").unwrap();
    assert_eq!(all.len(), 7, "tombstones must not appear in scan_all");
    assert_eq!(all, model.scan(b"k/"));
    assert_eq!(all[0].1, value("newer", 0), "newer table must win over older");
    assert_eq!(all[4].1, value("newest", 7), "newest table must win");
    assert_eq!(all[5].1, value("mem", 9), "memtable must win over tables");

    // A limit of 5 must return five live keys, not be shortened by tombstones.
    let five = db.scan_limit(b"k/", 5).unwrap();
    assert_eq!(five.len(), 5, "tombstones must not consume limit slots");
    assert_eq!(five, all[..5].to_vec());
    for limit in [0usize, 1, 2, 5, 7, 8] {
        check(&db, &model, b"k/", limit);
    }
    db.close().unwrap();
}

#[test]
fn scan_limit_measurement_over_four_tables_and_memtable() {
    let dir = TempDir::new("measure");
    let mut db = Db::open(&dir.0, SyncPolicy::Never).unwrap();
    db.set_compaction_trigger(None);
    let mut model = Model::default();

    // 4 SSTables of 2000 keys each with 50% overlapping prefixes: every
    // table holds the shared range 0..1000 plus its own disjoint range, so
    // each key is written by at most two tables and the overlap is exact.
    for table in 0..4usize {
        for n in 0..1000usize {
            let k = key("m/", n);
            let v = value(&format!("t{table}"), n);
            db.put(&k, &v).unwrap();
            model.put(&k, &v);
        }
        for n in 0..1000usize {
            let k = key("m/", 1000 + table * 1000 + n);
            let v = value(&format!("t{table}"), 1000 + n);
            db.put(&k, &v).unwrap();
            model.put(&k, &v);
        }
        db.flush().unwrap();
    }
    // 500 memtable puts.
    for n in 0..500usize {
        let k = key("m/", n * 3);
        let v = value("mem", n);
        db.put(&k, &v).unwrap();
        model.put(&k, &v);
    }
    assert_eq!(db.table_count(), 4, "measurement expects four SSTables");

    let expected = db.scan_all(b"m/").unwrap();
    assert_eq!(expected, model.scan(b"m/"));
    let expected100: Vec<_> = expected.iter().take(100).cloned().collect();
    assert_eq!(expected100.len(), 100);

    let mut samples = Vec::with_capacity(200);
    for _ in 0..200 {
        let start = Instant::now();
        let got = db.scan_limit(b"m/", 100).unwrap();
        samples.push(start.elapsed());
        assert_eq!(got, expected100, "merged output must equal scan_all truncated to 100");
    }
    samples.sort();
    let median = samples[samples.len() / 2];
    let p95 = samples[(samples.len() * 95) / 100];
    eprintln!(
        "task142 measurement: tables={} median={:?} p95={:?}",
        db.table_count(), median, p95
    );
    assert_eq!(db.table_count(), 4, "measurement must not change table_count");
    db.close().unwrap();
}
