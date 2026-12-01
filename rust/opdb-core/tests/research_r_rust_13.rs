//! Four writers use exclusive LSM ownership for read/modify/write.
use opdb_core::{lsm::{db::Db, SyncPolicy}, Error};
use std::{fs, path::PathBuf, sync::Barrier, thread, time::{Duration, Instant}};

const SEED: u64 = 733;
const OPS: usize = 100;
const WRITERS: usize = 4;
const SHA: &str = "0000000000000000000000000000000000000000";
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
