//! TASK-116: sustained LSM mixed workload and recovery.
//!
//! Drives the public `Db` API through at least 40 generations of binary-key
//! puts, overwrites, deletes and resurrections, periodically flushing,
//! compacting, closing and reopening. Point reads and ordered prefix scans are
//! compared against an independent `BTreeMap` oracle after every phase.

use opdb_core::lsm::db::Db;
use opdb_core::lsm::SyncPolicy;
use opdb_core::Op;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Deterministic xorshift64* generator: no external crates, reproducible.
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

    fn below(&mut self, bound: u64) -> u64 {
        self.next_u64() % bound
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "opdb-task116-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        TempDir(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Independent oracle: plain ordered map of live values.
struct Oracle {
    map: BTreeMap<Vec<u8>, Vec<u8>>,
}

impl Oracle {
    fn new() -> Self {
        Oracle { map: BTreeMap::new() }
    }

    fn apply(&mut self, ops: &[Op]) {
        for op in ops {
            self.apply_one(op);
        }
    }

    fn apply_one(&mut self, op: &Op) {
        match op {
            Op::Put(k, v) => {
                self.map.insert(k.clone(), v.clone());
            }
            Op::Delete(k) => {
                self.map.remove(k);
            }
        }
    }

    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.map.get(key).cloned()
    }

    fn scan(&self, prefix: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
        self.map
            .iter()
            .filter(|(k, _)| k.starts_with(prefix))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }
}

/// Binary key: 1-byte prefix family + 2-byte big-endian id.
fn key(prefix: u8, id: u16) -> Vec<u8> {
    let mut k = Vec::with_capacity(3);
    k.push(prefix);
    k.extend_from_slice(&id.to_be_bytes());
    k
}

fn value(generation: u64, id: u16, salt: u64) -> Vec<u8> {
    let mut v = Vec::with_capacity(16);
    v.extend_from_slice(&generation.to_be_bytes());
    v.extend_from_slice(&id.to_be_bytes());
    v.extend_from_slice(&salt.to_be_bytes());
    v.push(0x00);
    v.push(0xFF);
    v
}

const PREFIXES: [u8; 4] = [0x00, 0x01, 0x7F, 0xFF];
const KEY_SPACE: u16 = 48;
const GENERATIONS: u64 = 44;
const OPS_PER_GENERATION: usize = 24;

/// Compares every key in the key space plus a few absent keys, and ordered
/// prefix scans for each family, against the oracle.
fn verify(db: &Db, oracle: &Oracle, phase: &str) {
    for prefix in PREFIXES {
        for id in 0..KEY_SPACE {
            let k = key(prefix, id);
            let got = db.try_get(&k).expect("try_get");
            assert_eq!(got, oracle.get(&k), "{phase}: point read mismatch for {k:?}");
        }
        // Absent keys just past the key space.
        for id in KEY_SPACE..KEY_SPACE + 4 {
            let k = key(prefix, id);
            assert_eq!(db.try_get(&k).expect("try_get"), None, "{phase}: absent key {k:?}");
        }
        let expected = oracle.scan(&[prefix]);
        let got = db.scan_all(&[prefix]).expect("scan_all");
        assert_eq!(got, expected, "{phase}: prefix scan mismatch for {prefix:#04x}");
        // Ordered scan with a limit must be a prefix of the full ordered scan.
        for limit in [0usize, 1, 5, 17, 64] {
            let limited = db.scan_limit(&[prefix], limit).expect("scan_limit");
            let want: Vec<_> = expected.iter().take(limit).cloned().collect();
            assert_eq!(limited, want, "{phase}: scan_limit({limit}) mismatch for {prefix:#04x}");
        }
    }
    // Empty prefix returns the whole live key space in byte order.
    let all_expected: Vec<_> = oracle.map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    assert_eq!(db.scan_all(&[]).expect("scan_all empty"), all_expected, "{phase}: full scan");
}

/// Total bytes of all files in the database directory.
fn dir_bytes(dir: &PathBuf) -> u64 {
    fs::read_dir(dir)
        .expect("read_dir")
        .map(|e| e.expect("dir entry").metadata().expect("metadata").len())
        .sum()
}

#[test]
fn sustained_mixed_workload_across_generations_with_recovery() {
    let dir = TempDir::new("sustained");
    let mut rng = Rng::new(0x5EED_0116_C0DE_2024);
    let mut oracle = Oracle::new();
    let mut db = Db::open(&dir.0, SyncPolicy::EveryBatch).expect("open");
    // Exercise the public compaction trigger as well as explicit compaction.
    db.set_compaction_trigger(Some(4));

    let started = Instant::now();
    let mut total_ops: u64 = 0;
    let mut puts: u64 = 0;
    let mut overwrites: u64 = 0;
    let mut deletes: u64 = 0;
    let mut resurrections: u64 = 0;
    let mut flushes: u64 = 0;
    let mut compactions: u64 = 0;
    let mut reopens: u64 = 0;
    let mut max_tables: usize = 0;
    let mut max_bytes: u64 = 0;
    let mut deleted_keys: Vec<Vec<u8>> = Vec::new();

    for generation in 0..GENERATIONS {
        // Working copy of the oracle: updated after every operation so that
        // repeated keys within one batch are classified by their actual
        // transitions, not by the batch-start state.
        let mut working = Oracle {
            map: oracle.map.clone(),
        };
        let mut batch: Vec<Op> = Vec::with_capacity(OPS_PER_GENERATION);
        for _ in 0..OPS_PER_GENERATION {
            let prefix = PREFIXES[rng.below(PREFIXES.len() as u64) as usize];
            let id = rng.below(KEY_SPACE as u64) as u16;
            let k = key(prefix, id);
            let roll = rng.below(100);
            if roll < 55 {
                // Put or overwrite.
                let v = value(generation, id, rng.next_u64());
                if working.get(&k).is_some() {
                    overwrites += 1;
                } else {
                    puts += 1;
                }
                let op = Op::Put(k, v);
                working.apply_one(&op);
                batch.push(op);
            } else if roll < 80 {
                // Delete (may target an absent key).
                if working.get(&k).is_some() {
                    deletes += 1;
                    deleted_keys.push(k.clone());
                }
                let op = Op::Delete(k);
                working.apply_one(&op);
                batch.push(op);
            } else {
                // Resurrection: prefer a previously deleted key, else a fresh put.
                let target = if !deleted_keys.is_empty() && rng.below(2) == 0 {
                    let idx = rng.below(deleted_keys.len() as u64) as usize;
                    deleted_keys.swap_remove(idx)
                } else {
                    k
                };
                let id = u16::from_be_bytes([target[1], target[2]]);
                let v = value(generation, id, rng.next_u64());
                if working.get(&target).is_none() {
                    resurrections += 1;
                } else {
                    overwrites += 1;
                }
                let op = Op::Put(target, v);
                working.apply_one(&op);
                batch.push(op);
            }
        }
        total_ops += batch.len() as u64;
        db.write_batch(&batch).expect("write_batch");
        oracle.apply(&batch);

        // Every generation: verify reads and scans against the oracle.
        verify(&db, &oracle, &format!("generation {generation} after writes"));

        // Periodic flush: every 3rd generation, plus the final one.
        if generation % 3 == 2 || generation + 1 == GENERATIONS {
            db.flush().expect("flush");
            flushes += 1;
            verify(&db, &oracle, &format!("generation {generation} after flush"));
        }

        // Periodic explicit compaction: every 9th generation.
        if generation % 9 == 8 {
            let before = db.table_count();
            db.compact().expect("compact");
            if before >= 2 {
                compactions += 1;
            }
            verify(&db, &oracle, &format!("generation {generation} after compact"));
        }

        // Periodic close/reopen: every 5th generation and the final one.
        if generation % 5 == 4 || generation + 1 == GENERATIONS {
            db.close().expect("close");
            drop(db);
            db = Db::open(&dir.0, SyncPolicy::EveryBatch).expect("reopen");
            db.set_compaction_trigger(Some(4));
            reopens += 1;
            assert_eq!(db.torn_tail(), None, "unexpected torn tail after clean close");
            verify(&db, &oracle, &format!("generation {generation} after reopen"));
        }

        max_tables = max_tables.max(db.table_count());
        max_bytes = max_bytes.max(dir_bytes(&dir.0));
    }

    // Continued writes after the last reopen must be durable and visible.
    let mut tail_ops = Vec::new();
    for id in 0..8u16 {
        let k = key(0x02, id);
        let v = value(GENERATIONS, id, 0xABCD);
        tail_ops.push(Op::Put(k, v));
    }
    for id in 0..4u16 {
        tail_ops.push(Op::Delete(key(0x00, id)));
    }
    total_ops += tail_ops.len() as u64;
    db.write_batch(&tail_ops).expect("post-reopen write_batch");
    oracle.apply(&tail_ops);
    verify(&db, &oracle, "after post-reopen writes");

    db.flush().expect("final flush");
    flushes += 1;
    db.close().expect("final close");
    drop(db);
    let db = Db::open(&dir.0, SyncPolicy::EveryBatch).expect("final reopen");
    reopens += 1;
    verify(&db, &oracle, "after final reopen");
    max_tables = max_tables.max(db.table_count());
    max_bytes = max_bytes.max(dir_bytes(&dir.0));

    let elapsed = started.elapsed();

    // Report actual counts.
    eprintln!(
        "TASK-116: generations={GENERATIONS} ops={total_ops} puts={puts} overwrites={overwrites} \
         deletes={deletes} resurrections={resurrections} flushes={flushes} compactions={compactions} \
         reopens={reopens} max_tables={max_tables} max_bytes={max_bytes} elapsed_ms={}",
        elapsed.as_millis()
    );

    // Acceptance bounds: sustained workload, real recovery, bounded runtime and size.
    assert!(GENERATIONS >= 40, "at least 40 generations");
    assert!(flushes >= 10, "expected periodic flushes, got {flushes}");
    assert!(reopens >= 8, "expected periodic reopens, got {reopens}");
    assert!(compactions >= 1, "expected at least one compaction, got {compactions}");
    assert!(overwrites > 0, "expected repeated overwrites");
    assert!(deletes > 0, "expected deletes");
    assert!(resurrections > 0, "expected resurrections");
    assert!(max_tables <= 4, "compaction trigger should bound live tables, saw {max_tables}");
    assert!(max_bytes <= 8 * 1024 * 1024, "database grew to {max_bytes} bytes");
    assert!(elapsed <= Duration::from_secs(120), "workload took {elapsed:?}");
}
