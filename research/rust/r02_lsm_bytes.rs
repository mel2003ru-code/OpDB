use opdb_core::lsm::db::Db;
use opdb_core::lsm::SyncPolicy;
use opdb_core::Op;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_ROWS: usize = 5_000;
const MAX_UPDATES: usize = 1_000;
const MAX_HOT_KEYS: usize = 64;
const WAL_HEADER_BYTES: u64 = 12;
type Model = BTreeMap<Vec<u8>, Vec<u8>>;

#[derive(Debug)]
pub struct Report {
    pub seed: u64,
    pub rows: usize,
    pub hot_keys: usize,
    pub updates_per_round: usize,
    pub successful_updates: usize,
    pub oracle_checks: usize,
    pub submitted_key_value_bytes: u64,
    pub wal_record_bytes: u64,
    pub first_flush_sst_bytes: u64,
    pub second_flush_sst_bytes: u64,
    pub compaction_input_sst_bytes: u64,
    pub compaction_output_sst_bytes: u64,
    pub logical_write_bytes: u64,
    pub write_amplification_x100: u64,
}

struct TempCleanup(PathBuf);
impl Drop for TempCleanup {
    fn drop(&mut self) {
        if let (Some(parent), Some(name)) = (self.0.parent(), self.0.file_name()) {
            let mut lock_name = std::ffi::OsString::from(".");
            lock_name.push(name);
            lock_name.push(".opdb-lsm-lock");
            let _ = fs::remove_file(parent.join(lock_name));
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
    *state >> 32
}

fn key(id: usize) -> Vec<u8> { (id as u64).to_be_bytes().to_vec() }

fn value(state: &mut u64) -> Vec<u8> {
    let mut out = vec![(next(state) % 16) as u8, (next(state) % 128) as u8];
    out.extend_from_slice(&((next(state) % 2_001) as i64 - 1_000).to_be_bytes());
    out
}

fn payload_bytes(ops: &[Op]) -> u64 {
    ops.iter().map(|op| match op {
        Op::Put(k, v) => (k.len() + v.len()) as u64,
        Op::Delete(k) => k.len() as u64,
    }).sum()
}

fn check(db: &Db, model: &Model, checks: &mut usize) -> Result<(), String> {
    let actual = db.scan_all(b"").map_err(|error| format!("LSM scan failed: {error:?}"))?;
    let expected = model.iter().map(|(k, v)| (k.clone(), v.clone())).collect::<Vec<_>>();
    if actual != expected {
        return Err("R-RUST-07 oracle mismatch: LSM live rows differ from independent BTreeMap".to_owned());
    }
    *checks = checks.saturating_add(1);
    Ok(())
}

fn sst_bytes(dir: &Path) -> Result<(usize, u64), String> {
    let mut count = 0usize;
    let mut bytes = 0u64;
    for item in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let item = item.map_err(|e| e.to_string())?;
        let name = item.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("sst-") && name.ends_with(".sst") {
            count += 1;
            bytes = bytes.checked_add(item.metadata().map_err(|e| e.to_string())?.len())
                .ok_or_else(|| "SST byte count overflow".to_owned())?;
        }
    }
    Ok((count, bytes))
}

fn wal_record_bytes(dir: &Path) -> Result<u64, String> {
    let mut count = 0usize;
    let mut bytes = 0u64;
    for item in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let item = item.map_err(|e| e.to_string())?;
        if item.file_name().to_string_lossy().starts_with("wal-") {
            count += 1;
            bytes = bytes.checked_add(item.metadata().map_err(|e| e.to_string())?.len())
                .ok_or_else(|| "WAL byte count overflow".to_owned())?;
        }
    }
    if count != 1 || bytes < WAL_HEADER_BYTES {
        return Err("expected one valid active WAL segment".to_owned());
    }
    Ok(bytes - WAL_HEADER_BYTES)
}

fn update_ops(seed: &mut u64, model: &mut Model, hot_keys: usize, count: usize) -> Vec<Op> {
    let mut ops = Vec::with_capacity(count);
    for _ in 0..count {
        let id = (next(seed) as usize) % hot_keys;
        let k = key(id);
        let mut v = model.get(&k).expect("selected row exists").clone();
        v[1] = v[1].wrapping_add(1);
        let amount = i64::from_be_bytes(v[2..10].try_into().expect("fixed value width"));
        v[2..10].copy_from_slice(&amount.wrapping_add(1).to_be_bytes());
        model.insert(k.clone(), v.clone());
        ops.push(Op::Put(k, v));
    }
    ops
}

pub fn run(seed: u64, rows: usize, updates: usize, hot_keys: usize, inject_model_fault: bool, dir: PathBuf) -> Result<Report, String> {
    if !(100..=MAX_ROWS).contains(&rows) || !(1..=MAX_UPDATES).contains(&updates)
        || hot_keys == 0 || hot_keys > rows || hot_keys > MAX_HOT_KEYS
    {
        return Err("invalid bounded R-RUST-07 configuration".to_owned());
    }
    if dir.exists() {
        return Err("R-RUST-07 refuses to reuse an existing directory".to_owned());
    }
    fs::create_dir(&dir).map_err(|e| format!("cannot create isolated directory: {e}"))?;
    let _cleanup = TempCleanup(dir.clone());
    let mut db = Db::open(&dir, SyncPolicy::EveryBatch).map_err(|e| format!("{e:?}"))?;
    let mut state = seed;
    let mut model = Model::new();
    let mut oracle_checks = 0usize;
    let mut initial = Vec::with_capacity(rows);
    for id in 0..rows {
        let k = key(id);
        let v = value(&mut state);
        model.insert(k.clone(), v.clone());
        initial.push(Op::Put(k, v));
    }
    let mut submitted = payload_bytes(&initial);
    db.write_batch(&initial).map_err(|e| format!("{e:?}"))?;
    check(&db, &model, &mut oracle_checks)?;

    let first_updates = update_ops(&mut state, &mut model, hot_keys, updates);
    submitted = submitted.checked_add(payload_bytes(&first_updates)).ok_or_else(|| "input byte count overflow".to_owned())?;
    db.write_batch(&first_updates).map_err(|e| format!("{e:?}"))?;
    if inject_model_fault {
        if let Some(first) = model.get_mut(&key(0)) { first[0] ^= 0x80; }
    }
    check(&db, &model, &mut oracle_checks)?;
    let wal_first = wal_record_bytes(&dir)?;
    db.flush().map_err(|e| format!("{e:?}"))?;
    check(&db, &model, &mut oracle_checks)?;
    let (tables_first, sst_first) = sst_bytes(&dir)?;
    if tables_first != 1 { return Err("expected one SSTable after first flush".to_owned()); }

    let second_updates = update_ops(&mut state, &mut model, hot_keys, updates);
    submitted = submitted.checked_add(payload_bytes(&second_updates)).ok_or_else(|| "input byte count overflow".to_owned())?;
    db.write_batch(&second_updates).map_err(|e| format!("{e:?}"))?;
    check(&db, &model, &mut oracle_checks)?;
    let wal_second = wal_record_bytes(&dir)?;
    db.flush().map_err(|e| format!("{e:?}"))?;
    check(&db, &model, &mut oracle_checks)?;
    let (tables_second, sst_second_total) = sst_bytes(&dir)?;
    if tables_second != 2 { return Err("expected two SSTables before compaction".to_owned()); }
    let sst_second = sst_second_total.checked_sub(sst_first).ok_or_else(|| "SST byte count regressed".to_owned())?;
    db.compact().map_err(|e| format!("{e:?}"))?;
    check(&db, &model, &mut oracle_checks)?;
    let (tables_compacted, sst_compacted) = sst_bytes(&dir)?;
    if tables_compacted != 1 { return Err("expected one SSTable after compaction".to_owned()); }
    db.close().map_err(|e| format!("{e:?}"))?;
    drop(db);
    let db = Db::open(&dir, SyncPolicy::EveryBatch).map_err(|e| format!("{e:?}"))?;
    check(&db, &model, &mut oracle_checks)?;
    drop(db);

    let wal_total = wal_first.checked_add(wal_second).ok_or_else(|| "WAL byte count overflow".to_owned())?;
    let logical_write_bytes = wal_total.checked_add(sst_first).and_then(|n| n.checked_add(sst_second))
        .and_then(|n| n.checked_add(sst_compacted)).ok_or_else(|| "logical byte count overflow".to_owned())?;
    let write_amplification_x100 = logical_write_bytes.saturating_mul(100) / submitted.max(1);
    Ok(Report {
        seed, rows, hot_keys, updates_per_round: updates, successful_updates: updates.saturating_mul(2), oracle_checks,
        submitted_key_value_bytes: submitted, wal_record_bytes: wal_total,
        first_flush_sst_bytes: sst_first, second_flush_sst_bytes: sst_second,
        compaction_input_sst_bytes: sst_second_total, compaction_output_sst_bytes: sst_compacted,
        logical_write_bytes, write_amplification_x100,
    })
}
