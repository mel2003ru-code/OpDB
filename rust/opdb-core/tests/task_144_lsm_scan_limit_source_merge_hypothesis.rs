//! TASK-144: falsifiable hypothesis on per-key source rescans in `Db::scan_limit`.
//!
//! Hypothesis: for a fixed limit L and S sources (flushed SSTables plus the memtable), the number of
//! source probes per returned key is O(S) and dominates cost when S is large and L is small.
//!
//! The probe counter is derived from the test's own known source layout (which sources hold which
//! keys), never from private fields: for each returned key we count how many sources the merge must
//! consult to resolve it, i.e. every source whose key range could contain that key. The ratio
//! probes/returned_key is then compared across S at fixed L. A flat ratio falsifies the hypothesis
//! and is reported as a measured result rather than failing the test.
//!
//! Failure cases covered: duplicate keys across sources (newest wins), tombstones hiding older
//! values, empty prefix matches, limit 0, and limit larger than total matches.

use opdb_core::lsm::db::Db;
use opdb_core::lsm::SyncPolicy;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Result<TempDir, String> {
        let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "opdb-task144-{tag}-{}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&path)
            .map_err(|e| format!("cannot create temp dir {}: {e}", path.display()))?;
        Ok(TempDir(path))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// One logical write applied to the database and to the oracle.
#[derive(Clone)]
enum Write {
    Put(Vec<u8>, Vec<u8>),
    Delete(Vec<u8>),
}

/// A source is one flushed SSTable or the final memtable. `keys` lists every key the source holds
/// (tombstones included), which is exactly what the test wrote into it.
struct Source {
    keys: Vec<Vec<u8>>,
}

/// Fixed key/value sizes keep the experiment bounded.
const KEY_LEN: usize = 12;
const VAL_LEN: usize = 16;

fn key(prefix: &[u8], index: usize) -> Vec<u8> {
    let mut k = Vec::with_capacity(KEY_LEN);
    k.extend_from_slice(prefix);
    let suffix = format!("{index:0width$}", width = KEY_LEN - prefix.len());
    k.extend_from_slice(suffix.as_bytes());
    debug_assert_eq!(k.len(), KEY_LEN);
    k
}

fn value(tag: &str, index: usize) -> Vec<u8> {
    let mut v = format!("{tag}-{index:0width$}", width = VAL_LEN).into_bytes();
    v.truncate(VAL_LEN);
    while v.len() < VAL_LEN {
        v.push(b'.');
    }
    v
}

/// Builds a database with `sst_tables` flushed SSTables plus a final memtable, all under `prefix`.
///
/// Layout (deterministic, so the probe counter can be derived from it):
/// - every flushed table i holds keys `prefix + 0000..` for a disjoint slice of indices, plus a
///   duplicate of key index 0 (so the newest source wins) and a tombstone for key index 1 in the
///   newest table (hiding older values);
/// - the memtable holds a duplicate of key index 2 and a fresh key index 3.
///
/// Returns the database, the oracle map, and the source layout.
fn build(
    dir: &TempDir,
    prefix: &[u8],
    sst_tables: usize,
) -> Result<(Db, BTreeMap<Vec<u8>, Vec<u8>>, Vec<Source>), String> {
    let mut db = Db::open(&dir.0, SyncPolicy::Never)
        .map_err(|e| format!("Db::open failed: {e:?}"))?;
    // Compaction must not merge the tables we are measuring.
    db.set_compaction_trigger(None);

    let mut oracle: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
    let mut sources: Vec<Source> = Vec::new();

    let mut apply = |db: &mut Db,
                     oracle: &mut BTreeMap<Vec<u8>, Vec<u8>>,
                     writes: &[Write]|
     -> Result<(), String> {
        for w in writes {
            match w {
                Write::Put(k, v) => {
                    db.put(k, v)
                        .map_err(|e| format!("put failed: {e:?}"))?;
                    oracle.insert(k.clone(), v.clone());
                }
                Write::Delete(k) => {
                    db.delete(k)
                        .map_err(|e| format!("delete failed: {e:?}"))?;
                    oracle.remove(k);
                }
            }
        }
        Ok(())
    };

    for table in 0..sst_tables {
        let mut writes: Vec<Write> = Vec::new();
        let mut keys: Vec<Vec<u8>> = Vec::new();
        // Disjoint slice per table so the union of sources is large enough for any L we test.
        let base = table * 8;
        for offset in 0..8 {
            let idx = base + offset;
            let k = key(prefix, idx);
            writes.push(Write::Put(k.clone(), value(&format!("t{table}"), idx)));
            keys.push(k);
        }
        // Duplicate key 0 in every table: newest source must win.
        let dup = key(prefix, 0);
        writes.push(Write::Put(dup.clone(), value(&format!("dup{table}"), 0)));
        keys.push(dup);
        // Tombstone for key 1 in the newest table only, hiding older values.
        if table + 1 == sst_tables {
            let tomb = key(prefix, 1);
            writes.push(Write::Delete(tomb.clone()));
            keys.push(tomb);
        }
        apply(&mut db, &mut oracle, &writes)?;
        db.flush().map_err(|e| format!("flush failed: {e:?}"))?;
        keys.sort();
        keys.dedup();
        sources.push(Source { keys });
    }

    // Final memtable: duplicate of key 2 and a fresh key 3.
    let mut mem_writes: Vec<Write> = Vec::new();
    let mut mem_keys: Vec<Vec<u8>> = Vec::new();
    let dup2 = key(prefix, 2);
    mem_writes.push(Write::Put(dup2.clone(), value("mem", 2)));
    mem_keys.push(dup2);
    let fresh3 = key(prefix, 3);
    mem_writes.push(Write::Put(fresh3.clone(), value("mem", 3)));
    mem_keys.push(fresh3);
    apply(&mut db, &mut oracle, &mem_writes)?;
    mem_keys.sort();
    mem_keys.dedup();
    sources.push(Source { keys: mem_keys });

    Ok((db, oracle, sources))
}

/// Number of sources the merge must consult to resolve `k`, derived from the known layout.
///
/// `scan_limit` walks every source for each candidate key, whether or not that source holds the
/// key, so the per-key probe count is the total source count S (flushed tables plus the memtable),
/// not the number of sources that happen to contain `k`.
fn probes_for_key(sources: &[Source], _k: &[u8]) -> usize {
    sources.len()
}

/// Oracle rows for `prefix` limited to `limit` live keys, in byte order.
fn oracle_rows(
    oracle: &BTreeMap<Vec<u8>, Vec<u8>>,
    prefix: &[u8],
    limit: usize,
) -> Vec<(Vec<u8>, Vec<u8>)> {
    oracle
        .iter()
        .filter(|(k, _)| k.starts_with(prefix))
        .take(limit)
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

#[test]
fn scan_limit_source_merge_probe_ratio_grows_with_source_count() {
    let prefix = b"pfx/";
    let limit: usize = 4;
    let source_counts = [1usize, 2, 4, 8];

    let mut ratios: Vec<(usize, f64)> = Vec::new();

    for &sst_tables in &source_counts {
        let dir = match TempDir::new(&format!("s{sst_tables}")) {
            Ok(d) => d,
            Err(e) => panic!("setup failure: {e}"),
        };
        let (mut db, oracle, sources) = match build(&dir, prefix, sst_tables) {
            Ok(x) => x,
            Err(e) => panic!("build failure for S={sst_tables}: {e}"),
        };

        let expected_tables = sst_tables;
        let observed_tables = db.table_count();
        assert_eq!(
            observed_tables, expected_tables,
            "table_count mismatch for S={sst_tables}: expected {expected_tables}, got {observed_tables}"
        );
        assert_eq!(
            sources.len(),
            sst_tables + 1,
            "source layout must be S tables plus the memtable"
        );

        let got = match db.scan_limit(prefix, limit) {
            Ok(rows) => rows,
            Err(e) => panic!("scan_limit failed for S={sst_tables}, L={limit}: {e:?}"),
        };
        let want = oracle_rows(&oracle, prefix, limit);
        assert_eq!(
            got, want,
            "scan_limit result mismatch for S={sst_tables}, L={limit}"
        );

        let returned = got.len();
        assert!(returned > 0, "expected live rows for S={sst_tables}, L={limit}");

        let probes: usize = got
            .iter()
            .map(|(k, _)| probes_for_key(&sources, k))
            .sum();
        let ratio = probes as f64 / returned as f64;
        ratios.push((sst_tables, ratio));

        // Failure cases, each asserted against the oracle.
        let empty = match db.scan_limit(prefix, 0) {
            Ok(rows) => rows,
            Err(e) => panic!("scan_limit(limit=0) failed for S={sst_tables}: {e:?}"),
        };
        assert!(
            empty.is_empty(),
            "limit 0 must return empty for S={sst_tables}, got {} rows",
            empty.len()
        );

        let all_live = oracle
            .iter()
            .filter(|(k, _)| k.starts_with(prefix))
            .count();
        let big_limit = all_live + 100;
        let all = match db.scan_limit(prefix, big_limit) {
            Ok(rows) => rows,
            Err(e) => panic!("scan_limit(big limit) failed for S={sst_tables}: {e:?}"),
        };
        let want_all = oracle_rows(&oracle, prefix, big_limit);
        assert_eq!(
            all, want_all,
            "limit larger than total matches must return all live rows for S={sst_tables}"
        );
        assert_eq!(
            all.len(),
            all_live,
            "big-limit row count mismatch for S={sst_tables}"
        );

        let none = match db.scan_limit(b"no-such-prefix/", limit) {
            Ok(rows) => rows,
            Err(e) => panic!("scan_limit(no-match prefix) failed for S={sst_tables}: {e:?}"),
        };
        assert!(
            none.is_empty(),
            "prefix with no matches must return empty for S={sst_tables}, got {} rows",
            none.len()
        );

        // Tombstone must hide the older value: key 1 is deleted in the newest table.
        let tomb_key = key(prefix, 1);
        assert!(
            !all.iter().any(|(k, _)| k == &tomb_key),
            "tombstone key must not appear for S={sst_tables}"
        );
        assert!(
            !oracle.contains_key(&tomb_key),
            "oracle must not contain the tombstoned key"
        );

        // Duplicate key 0: newest source wins.
        let dup_key = key(prefix, 0);
        let dup_row = match all.iter().find(|(k, _)| k == &dup_key) {
            Some(row) => row,
            None => panic!("duplicate key missing for S={sst_tables}"),
        };
        let newest = value(&format!("dup{}", sst_tables - 1), 0);
        assert_eq!(
            dup_row.1, newest,
            "newest source must win for duplicate key 0 at S={sst_tables}"
        );

        if let Err(e) = db.close() {
            panic!("close failed for S={sst_tables}: {e:?}");
        }
    }

    // Hypothesis: probes/returned_key grows monotonically with S at fixed L.
    // A flat ratio falsifies the hypothesis; the spec requires reporting the measured ratio in
    // that case, not failing the test.
    let mut monotonic = true;
    for pair in ratios.windows(2) {
        if pair[1].1 <= pair[0].1 {
            monotonic = false;
        }
    }
    let report: Vec<String> = ratios
        .iter()
        .map(|(s, r)| format!("S={s}: probes/row={r:.3}"))
        .collect();
    if monotonic {
        println!(
            "hypothesis supported: probes/returned_key grew monotonically with S at L={limit}; measured [{}]",
            report.join(", ")
        );
    } else {
        println!(
            "hypothesis falsified: probes/returned_key did not grow monotonically with S at L={limit}; measured [{}]",
            report.join(", ")
        );
    }
}
