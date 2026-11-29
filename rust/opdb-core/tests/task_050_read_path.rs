use opdb_core::lsm::db::Db;
use opdb_core::lsm::SyncPolicy;
use opdb_core::Op;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

fn dir(name: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("opdb-core-test-{}-{}", std::process::id(), name));
    let _ = fs::remove_dir_all(&p);
    p
}

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn key(&mut self) -> Vec<u8> {
        vec![b'k', b'a' + (self.next() % 10) as u8, (self.next() % 5) as u8]
    }
    fn batch(&mut self) -> Vec<Op> {
        (0..1 + self.next() % 4)
            .map(|_| {
                if self.next() % 3 == 0 {
                    Op::Delete(self.key())
                } else {
                    Op::Put(self.key(), (0..self.next() % 6).map(|_| (self.next() % 256) as u8).collect())
                }
            })
            .collect()
    }
}

type Model = BTreeMap<Vec<u8>, Vec<u8>>;

fn apply(model: &mut Model, ops: &[Op]) {
    for op in ops {
        match op {
            Op::Put(k, v) => {
                model.insert(k.clone(), v.clone());
            }
            Op::Delete(k) => {
                model.remove(k);
            }
        }
    }
}

fn check(db: &Db, model: &Model) {
    for first in b'a'..=b'j' {
        for second in 0..5u8 {
            let key = vec![b'k', first, second];
            let want = model.get(&key).cloned();
            assert_eq!(db.try_get(&key).unwrap(), want, "try_get {:?}", key);
            assert_eq!(db.get(&key), want, "get {:?}", key);
        }
    }
    assert_eq!(db.get(b"never-written"), None);
    assert_eq!(db.scan_all(b"").unwrap(), model.iter().map(|(k, v)| (k.clone(), v.clone())).collect::<Vec<_>>());
}

#[test]
fn reads_match_the_model_across_many_flushes_and_reopens_for_20_seeds() {
    for seed in 1..=20u64 {
        let d = dir(&format!("t050-model-{seed}"));
        let mut rng = Lcg(seed * 7);
        let mut model = Model::new();
        let mut db = Db::open(&d, SyncPolicy::Never).unwrap();
        let mut flushes = 0usize;
        let mut since_flush = 0usize;
        let mut next_flush = 40 + (rng.next() % 41) as usize;
        for _ in 0..260 {
            let batch = rng.batch();
            db.write_batch(&batch).unwrap();
            apply(&mut model, &batch);
            since_flush += batch.len();
            if since_flush >= next_flush {
                db.flush().unwrap();
                flushes += 1;
                since_flush = 0;
                next_flush = 40 + (rng.next() % 41) as usize;
                assert_eq!(db.table_count(), flushes);
            }
            if rng.next() % 20 == 0 {
                db.close().unwrap();
                db = Db::open(&d, SyncPolicy::Never).unwrap();
                assert_eq!(db.torn_tail(), None);
                assert_eq!(db.table_count(), flushes);
            }
            check(&db, &model);
        }
        assert!(flushes >= 3, "seed {seed}: only {flushes} flushes, the test would not cover several tables");
        db.close().unwrap();
        fs::remove_dir_all(&d).unwrap();
    }
}

#[test]
fn a_tombstone_in_a_newer_table_hides_an_older_value_and_a_newer_value_hides_a_tombstone() {
    let d = dir("t050-shadow");
    let mut db = Db::open(&d, SyncPolicy::Never).unwrap();
    db.put(b"a", b"old").unwrap();
    db.put(b"b", b"keep").unwrap();
    db.flush().unwrap(); // table 1: a=old, b=keep
    db.delete(b"a").unwrap();
    db.put(b"c", b"x").unwrap();
    db.flush().unwrap(); // table 2: a=tombstone, c=x
    assert_eq!(db.get(b"a"), None);
    db.put(b"a", b"new").unwrap();
    db.flush().unwrap(); // table 3: a=new
    assert_eq!(db.get(b"a"), Some(b"new".to_vec()));
    db.delete(b"b").unwrap(); // only in the memtable
    assert_eq!(db.get(b"b"), None);
    assert_eq!(db.get(b"c"), Some(b"x".to_vec()));
    assert_eq!(db.table_count(), 3);
    assert_eq!(db.scan_all(b"").unwrap(), vec![(b"a".to_vec(), b"new".to_vec()), (b"c".to_vec(), b"x".to_vec())]);
    db.close().unwrap();
    let db = Db::open(&d, SyncPolicy::Never).unwrap();
    assert_eq!(db.get(b"a"), Some(b"new".to_vec()));
    // the delete of b is only in the WAL, not in a table: replay must still hide the flushed value
    assert_eq!(db.get(b"b"), None);
    assert_eq!(db.get(b"c"), Some(b"x".to_vec()));
    drop(db);
    fs::remove_dir_all(&d).unwrap();
}
