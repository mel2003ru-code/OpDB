use opdb_core::btree::BTree;
use std::collections::BTreeMap;

const INITIAL_ROWS: u64 = 300;
const MAX_OPS: usize = 10_000;

#[derive(Debug)]
pub struct Failure { pub message: String, pub step: usize, pub checks: usize }

#[derive(Debug)]
pub struct Report {
    pub seed: u64,
    pub ops: usize,
    pub tenants: usize,
    pub final_rows: usize,
    pub upserts: usize,
    pub deletes: usize,
    pub noops: usize,
    pub queries: usize,
    pub index_builds: usize,
    pub index_drops: usize,
    pub active_index_queries: usize,
    pub scan_queries: usize,
    pub oracle_row_checks: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row { tenant: u8, bucket: u8, value: i64 }

fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
    *state >> 32
}
fn id_key(id: u64) -> Vec<u8> { id.to_be_bytes().to_vec() }
fn encode(row: Row) -> Vec<u8> { [vec![row.tenant, row.bucket], row.value.to_be_bytes().to_vec()].concat() }
fn decode(bytes: &[u8]) -> Option<Row> {
    if bytes.len() != 10 { return None; }
    Some(Row { tenant: bytes[0], bucket: bytes[1], value: i64::from_be_bytes(bytes[2..10].try_into().ok()?) })
}
fn secondary_key(id: u64, row: Row) -> Vec<u8> { [vec![row.tenant, row.bucket], id.to_be_bytes().to_vec()].concat() }
fn fail(message: &str, step: usize, checks: usize) -> Failure { Failure { message: message.to_owned(), step, checks } }
fn truth_rows(model: &BTreeMap<u64, Row>) -> Vec<(Vec<u8>, Vec<u8>)> {
    model.iter().map(|(id, row)| (id_key(*id), encode(*row))).collect()
}
fn secondary_rows(model: &BTreeMap<u64, Row>) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut rows: Vec<_> = model.iter().map(|(id, row)| (secondary_key(*id, *row), row.value.to_be_bytes().to_vec())).collect();
    rows.sort_by(|left, right| left.0.cmp(&right.0));
    rows
}

pub fn run(seed: u64, ops: usize, tenants: usize, inject_model_fault: bool) -> Result<Report, Failure> {
    if !(1..=MAX_OPS).contains(&ops) || !(1..=32).contains(&tenants) {
        return Err(fail("R-RUST-09 workload bounds rejected", 0, 0));
    }
    let mut primary = BTree::new(4).map_err(|_| fail("invalid primary B-tree degree", 0, 0))?;
    let mut model = BTreeMap::new();
    for id in 0..INITIAL_ROWS {
        let row = Row { tenant: (id % tenants as u64) as u8, bucket: (id % 40) as u8, value: (id as i64 % 201) - 100 };
        primary.insert(id_key(id), encode(row));
        model.insert(id, row);
    }
    let mut secondary: Option<BTree> = None;
    let mut state = seed;
    let mut upserts = 0;
    let mut deletes = 0;
    let mut noops = 0;
    let mut queries = 0;
    let mut index_builds = 0;
    let mut index_drops = 0;
    let mut active_index_queries = 0;
    let mut scan_queries = 0;
    let mut oracle_row_checks = 0;

    for step in 0..ops {
        if step == 32 || step == 158 {
            let mut built = BTree::new(4).map_err(|_| fail("invalid secondary B-tree degree", step, oracle_row_checks))?;
            for (encoded_id, encoded_row) in primary.entries() {
                let id = u64::from_be_bytes(encoded_id.as_slice().try_into().map_err(|_| fail("invalid primary key", step, oracle_row_checks))?);
                let row = decode(&encoded_row).ok_or_else(|| fail("invalid primary value", step, oracle_row_checks))?;
                built.insert(secondary_key(id, row), row.value.to_be_bytes().to_vec());
            }
            secondary = Some(built);
            index_builds += 1;
        }
        if step == 95 {
            secondary = None;
            index_drops += 1;
        }

        let id = next(&mut state) % 380;
        match next(&mut state) % 4 {
            0 | 1 => {
                let replacement = Row {
                    tenant: (next(&mut state) % tenants as u64) as u8,
                    bucket: (next(&mut state) % 40) as u8,
                    value: (next(&mut state) % 201) as i64 - 100,
                };
                let key = id_key(id);
                let old_actual = primary.get(&key).and_then(decode);
                let old_oracle = model.get(&id).copied();
                if old_actual != old_oracle { return Err(fail("primary row differs before upsert", step, oracle_row_checks)); }
                if let (Some(index), Some(old)) = (&mut secondary, old_actual) {
                    if index.remove(&secondary_key(id, old)).is_none() {
                        return Err(fail("secondary index missed replaced row", step, oracle_row_checks));
                    }
                }
                primary.insert(key, encode(replacement));
                if let Some(index) = &mut secondary {
                    index.insert(secondary_key(id, replacement), replacement.value.to_be_bytes().to_vec());
                }
                model.insert(id, replacement);
                upserts += 1;
            }
            2 => {
                let key = id_key(id);
                let old_actual = primary.remove(&key).and_then(|value| decode(&value));
                let old_oracle = model.remove(&id);
                if old_actual != old_oracle { return Err(fail("primary row differs after delete", step, oracle_row_checks)); }
                if let (Some(index), Some(old)) = (&mut secondary, old_actual) {
                    if index.remove(&secondary_key(id, old)).is_none() {
                        return Err(fail("secondary index missed deleted row", step, oracle_row_checks));
                    }
                }
                deletes += 1;
            }
            _ => noops += 1,
        }

        if primary.entries() != truth_rows(&model) {
            return Err(fail("primary B-tree differs from independent oracle", step, oracle_row_checks));
        }
        oracle_row_checks += model.len();
        if let Some(index) = &secondary {
            if index.entries() != secondary_rows(&model) {
                return Err(fail("secondary B-tree lifecycle differs from independent oracle", step, oracle_row_checks));
            }
            oracle_row_checks += model.len();
        }

        let tenant = (next(&mut state) % tenants as u64) as u8;
        let low = (next(&mut state) % 40) as u8;
        let high = low + (next(&mut state) % (40 - low as u64)) as u8;
        let expected: i64 = model.values().filter(|row| row.tenant == tenant && row.bucket >= low && row.bucket <= high).map(|row| row.value).sum();
        let actual: i64;
        if let Some(index) = &secondary {
            let lower = [vec![tenant, low], vec![0; 8]].concat();
            let upper = [vec![tenant, high], vec![u8::MAX; 8]].concat();
            actual = index.range(Some(&lower), Some(&upper)).iter()
                .map(|(_, value)| i64::from_be_bytes(value.as_slice().try_into().expect("encoded aggregate value")))
                .sum();
            active_index_queries += 1;
        } else {
            actual = primary.entries().iter().filter_map(|(_, bytes)| decode(bytes))
                .filter(|row| row.tenant == tenant && row.bucket >= low && row.bucket <= high)
                .map(|row| row.value).sum();
            scan_queries += 1;
        }
        let expected = if inject_model_fault && step == 0 { expected.saturating_add(1) } else { expected };
        if actual != expected { return Err(fail("dynamic indexed/scan aggregate differs from oracle", step, oracle_row_checks)); }
        queries += 1;
    }
    Ok(Report { seed, ops, tenants, final_rows: model.len(), upserts, deletes, noops, queries,
        index_builds, index_drops, active_index_queries, scan_queries, oracle_row_checks })
}
