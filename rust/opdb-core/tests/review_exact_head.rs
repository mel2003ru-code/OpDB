mod probe_13_0 {
//! Four writers use exclusive LSM ownership for read/modify/write.
use opdb_core::{lsm::{db::Db, SyncPolicy}, Error};
use std::{fs, path::PathBuf, sync::Barrier, thread, time::{Duration, Instant}};

const SEED: u64 = 99913;
const OPS: usize = 117;
const WRITERS: usize = 7;
const SHA: &str = "3b9e5e89f5b4241bf2c7d01261b3a6282c1f6e3d";
const INJECT_MODEL_FAULT: bool = false;

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn counter(db: &Db) -> u64 {
    let value = db.try_get(b"counter").unwrap().unwrap();
    u64::from_be_bytes(value.try_into().unwrap())
}

#[test]
fn research_r_rust_13() {
    let dir = std::env::temp_dir().join(format!("opdb-r13-{}-{}-{}", std::process::id(), SEED, INJECT_MODEL_FAULT));
    fs::create_dir(&dir).unwrap();
    let scratch = Scratch(dir);
    let path = &scratch.0;
    let mut initial = Db::open(path, SyncPolicy::EveryBatch).unwrap();
    initial.put(b"counter", &SEED.to_be_bytes()).unwrap();
    initial.close().unwrap();
    let gate = Barrier::new(WRITERS);
    thread::scope(|scope| {
        for worker in 0..WRITERS {
            let gate = &gate;
            scope.spawn(move || {
                gate.wait();
                for _ in (worker..OPS).step_by(WRITERS) {
                    let until = Instant::now() + Duration::from_secs(15);
                    let mut db = loop {
                        match Db::open(path, SyncPolicy::EveryBatch) {
                            Ok(db) => break db,
                            Err(Error::Busy) if Instant::now() < until => thread::sleep(Duration::from_millis(1)),
                            Err(error) => panic!("writer open failed: {:?}", error),
                        }
                    };
                    let next = counter(&db).wrapping_add(1);
                    db.put(b"counter", &next.to_be_bytes()).unwrap();
                    db.close().unwrap();
                }
            });
        }
    });
    let reopened = Db::open(path, SyncPolicy::EveryBatch).unwrap();
    assert_eq!(counter(&reopened), SEED.wrapping_add(OPS as u64).wrapping_add(u64::from(INJECT_MODEL_FAULT)));
    println!(r#"{{"hypothesis":"R-RUST-13","engine":"rust_lsm","result":"PASS","seed":{},"commit":"{}","config":{{"writers":{},"increments":{}}},"limits":"exclusive open serializes writers; concurrent read snapshots unsupported"}}"#, SEED,SHA,WRITERS,OPS);
}

}
mod probe_13_1 {
//! Four writers use exclusive LSM ownership for read/modify/write.
use opdb_core::{lsm::{db::Db, SyncPolicy}, Error};
use std::{fs, path::PathBuf, sync::Barrier, thread, time::{Duration, Instant}};

const SEED: u64 = 99913;
const OPS: usize = 117;
const WRITERS: usize = 7;
const SHA: &str = "3b9e5e89f5b4241bf2c7d01261b3a6282c1f6e3d";
const INJECT_MODEL_FAULT: bool = true;

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn counter(db: &Db) -> u64 {
    let value = db.try_get(b"counter").unwrap().unwrap();
    u64::from_be_bytes(value.try_into().unwrap())
}

#[test]
#[should_panic(expected = "assertion")]
fn research_r_rust_13() {
    let dir = std::env::temp_dir().join(format!("opdb-r13-{}-{}-{}", std::process::id(), SEED, INJECT_MODEL_FAULT));
    fs::create_dir(&dir).unwrap();
    let scratch = Scratch(dir);
    let path = &scratch.0;
    let mut initial = Db::open(path, SyncPolicy::EveryBatch).unwrap();
    initial.put(b"counter", &SEED.to_be_bytes()).unwrap();
    initial.close().unwrap();
    let gate = Barrier::new(WRITERS);
    thread::scope(|scope| {
        for worker in 0..WRITERS {
            let gate = &gate;
            scope.spawn(move || {
                gate.wait();
                for _ in (worker..OPS).step_by(WRITERS) {
                    let until = Instant::now() + Duration::from_secs(15);
                    let mut db = loop {
                        match Db::open(path, SyncPolicy::EveryBatch) {
                            Ok(db) => break db,
                            Err(Error::Busy) if Instant::now() < until => thread::sleep(Duration::from_millis(1)),
                            Err(error) => panic!("writer open failed: {:?}", error),
                        }
                    };
                    let next = counter(&db).wrapping_add(1);
                    db.put(b"counter", &next.to_be_bytes()).unwrap();
                    db.close().unwrap();
                }
            });
        }
    });
    let reopened = Db::open(path, SyncPolicy::EveryBatch).unwrap();
    assert_eq!(counter(&reopened), SEED.wrapping_add(OPS as u64).wrapping_add(u64::from(INJECT_MODEL_FAULT)));
    println!(r#"{{"hypothesis":"R-RUST-13","engine":"rust_lsm","result":"PASS","seed":{},"commit":"{}","config":{{"writers":{},"increments":{}}},"limits":"exclusive open serializes writers; concurrent read snapshots unsupported"}}"#, SEED,SHA,WRITERS,OPS);
}

}
mod probe_14_0 {
//! Cost guard model with an actual native B-tree lookup or flat-row fallback.
use opdb_core::btree::BTree;
const SEED: u64 = 99913;
const OPS: usize = 151;
const KEYS: usize = 1;
const SHA: &str = "3b9e5e89f5b4241bf2c7d01261b3a6282c1f6e3d";
const INJECT_MODEL_FAULT: bool = false;

#[test]
fn research_r_rust_14() {
    let rows: Vec<_> = (0..KEYS as u64).map(|id| (id, SEED ^ id)).collect();
    let mut index = BTree::new(3).unwrap();
    for &(id, value) in &rows {
        index.insert(id.to_be_bytes().to_vec(), value.to_be_bytes().to_vec());
    }
    // Query count, scan cost, index cost, confidence %, validity, full cost, expected route.
    let cases = [(200,40,3,98,true,1310,true),(20,40,3,98,true,1310,false),
        (200,40,3,20,true,1310,false),(200,40,3,98,false,1310,false),(200,5,5,100,true,0,false)];
    let mut accepted = 0;
    for step in 0..OPS {
        let (queries,scan,lookup,confidence,valid,full_cost,expected) = cases[step % cases.len()];
        let allowed = valid && confidence >= 90 && queries * (scan - lookup) > full_cost;
        assert_eq!(allowed, expected ^ (step == 0 && INJECT_MODEL_FAULT));
        let id = (SEED.wrapping_add(step as u64)) % KEYS as u64;
        let oracle = rows.iter().find(|row| row.0 == id).unwrap().1;
        let answer = if allowed {
            accepted += 1;
            u64::from_be_bytes(index.get(&id.to_be_bytes()).unwrap().try_into().unwrap())
        } else { oracle };
        assert_eq!(answer, SEED ^ id);
    }
    println!(r#"{{"hypothesis":"R-RUST-14","engine":"rust_btree","result":"PASS","seed":{},"commit":"{}","evidence":{{"accepted":{},"fallback":{}}},"limits":"synthetic costs and test-only routing"}}"#, SEED,SHA,accepted,OPS-accepted);
}

}
mod probe_14_1 {
//! Cost guard model with an actual native B-tree lookup or flat-row fallback.
use opdb_core::btree::BTree;
const SEED: u64 = 99913;
const OPS: usize = 151;
const KEYS: usize = 1;
const SHA: &str = "3b9e5e89f5b4241bf2c7d01261b3a6282c1f6e3d";
const INJECT_MODEL_FAULT: bool = true;

#[test]
#[should_panic(expected = "assertion")]
fn research_r_rust_14() {
    let rows: Vec<_> = (0..KEYS as u64).map(|id| (id, SEED ^ id)).collect();
    let mut index = BTree::new(3).unwrap();
    for &(id, value) in &rows {
        index.insert(id.to_be_bytes().to_vec(), value.to_be_bytes().to_vec());
    }
    // Query count, scan cost, index cost, confidence %, validity, full cost, expected route.
    let cases = [(200,40,3,98,true,1310,true),(20,40,3,98,true,1310,false),
        (200,40,3,20,true,1310,false),(200,40,3,98,false,1310,false),(200,5,5,100,true,0,false)];
    let mut accepted = 0;
    for step in 0..OPS {
        let (queries,scan,lookup,confidence,valid,full_cost,expected) = cases[step % cases.len()];
        let allowed = valid && confidence >= 90 && queries * (scan - lookup) > full_cost;
        assert_eq!(allowed, expected ^ (step == 0 && INJECT_MODEL_FAULT));
        let id = (SEED.wrapping_add(step as u64)) % KEYS as u64;
        let oracle = rows.iter().find(|row| row.0 == id).unwrap().1;
        let answer = if allowed {
            accepted += 1;
            u64::from_be_bytes(index.get(&id.to_be_bytes()).unwrap().try_into().unwrap())
        } else { oracle };
        assert_eq!(answer, SEED ^ id);
    }
    println!(r#"{{"hypothesis":"R-RUST-14","engine":"rust_btree","result":"PASS","seed":{},"commit":"{}","evidence":{{"accepted":{},"fallback":{}}},"limits":"synthetic costs and test-only routing"}}"#, SEED,SHA,accepted,OPS-accepted);
}

}