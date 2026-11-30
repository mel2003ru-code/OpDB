use opdb_core::lsm::compaction::merge_tables;
use opdb_core::lsm::db::Db;
use opdb_core::lsm::sstable::{write_sstable, SsTable};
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
    assert_eq!(db.scan_all(b"").unwrap(), model.iter().map(|(k, v)| (k.clone(), v.clone())).collect::<Vec<_>>());
    for first in b'a'..=b'j' {
        for second in 0..5u8 {
            let key = vec![b'k', first, second];
            assert_eq!(db.try_get(&key).unwrap(), model.get(&key).cloned());
        }
    }
}

fn ssts(d: &PathBuf) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".sst")).collect();
    v.sort();
    v
}

fn sst_bytes(d: &PathBuf) -> u64 {
    ssts(d).iter().map(|n| fs::metadata(d.join(n)).unwrap().len()).sum()
}

#[test]
fn merge_tables_hand_case() {
    let d = dir("t051-merge");
    fs::create_dir_all(&d).unwrap();
    write_sstable(d.join("1.sst"), &[
        (b"a".to_vec(), Some(b"1".to_vec())), (b"b".to_vec(), Some(b"1".to_vec())), (b"c".to_vec(), None),
    ]).unwrap();
    write_sstable(d.join("2.sst"), &[
        (b"a".to_vec(), Some(b"2".to_vec())), (b"b".to_vec(), None), (b"d".to_vec(), Some(b"4".to_vec())),
    ]).unwrap();
    let t1 = SsTable::open(d.join("1.sst")).unwrap();
    let t2 = SsTable::open(d.join("2.sst")).unwrap();
    assert_eq!(merge_tables(&[&t1, &t2]).unwrap(), vec![(b"a".to_vec(), b"2".to_vec()), (b"d".to_vec(), b"4".to_vec())]);
    assert_eq!(merge_tables(&[&t2, &t1]).unwrap(), vec![(b"a".to_vec(), b"1".to_vec()), (b"b".to_vec(), b"1".to_vec()),
        (b"d".to_vec(), b"4".to_vec())]);
    drop((t1, t2));
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn auto_compaction_keeps_the_model_for_20_seeds() {
    for seed in 1..=20u64 {
        let d = dir(&format!("t051-model-{seed}"));
        let mut rng = Lcg(seed * 13);
        let mut model = Model::new();
        let mut db = Db::open(&d, SyncPolicy::Never).unwrap();
        db.set_compaction_trigger(Some(4));
        let mut compactions = 0;
        for step in 0..300 {
            let batch = rng.batch();
            db.write_batch(&batch).unwrap();
            apply(&mut model, &batch);
            if step % 20 == 19 {
                let before = db.table_count();
                db.flush().unwrap();
                if before == 3 {
                    assert_eq!(db.table_count(), if model.is_empty() { 0 } else { 1 });
                    compactions += 1;
                }
                assert!(db.table_count() < 4);
            }
            if rng.next() % 25 == 0 {
                db.close().unwrap();
                db = Db::open(&d, SyncPolicy::Never).unwrap();
                db.set_compaction_trigger(Some(4));
            }
            check(&db, &model);
        }
        assert!(compactions >= 2, "seed {seed}: {compactions}");
        db.close().unwrap();
        fs::remove_dir_all(&d).unwrap();
    }
}

#[test]
fn compaction_shrinks_overwritten_data_to_one_table() {
    let d = dir("t051-shrink");
    let mut db = Db::open(&d, SyncPolicy::Never).unwrap();
    let mut model = Model::new();
    for round in 0..3u8 {
        for k in 0..200u32 {
            let key = format!("key{k:04}").into_bytes();
            let value = vec![round; 40];
            db.put(&key, &value).unwrap();
            model.insert(key, value);
        }
        db.flush().unwrap();
    }
    assert_eq!(db.table_count(), 3);
    let before = sst_bytes(&d);
    db.compact().unwrap();
    assert_eq!(db.table_count(), 1);
    assert_eq!(ssts(&d).len(), 1);
    assert!(sst_bytes(&d) < before / 2, "{} vs {}", sst_bytes(&d), before);
    check(&db, &model);
    db.compact().unwrap(); // a no-op with one table
    assert_eq!(db.table_count(), 1);
    db.close().unwrap();
    let db = Db::open(&d, SyncPolicy::Never).unwrap();
    check(&db, &model);
    drop(db);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn writes_after_a_compaction_survive_a_crash() {
    // The rule that matters: the compacted table must not make open treat the live WAL as already flushed.
    let d = dir("t051-wal");
    let mut db = Db::open(&d, SyncPolicy::EveryBatch).unwrap();
    for i in 0..3u8 {
        db.put(&[b'a', i], b"old").unwrap();
        db.flush().unwrap();
    }
    db.compact().unwrap();
    db.put(b"after", b"compaction").unwrap();
    db.delete(&[b'a', 0]).unwrap();
    drop(db); // no close: a crash
    let mut db = Db::open(&d, SyncPolicy::EveryBatch).unwrap();
    assert_eq!(db.try_get(b"after").unwrap(), Some(b"compaction".to_vec()));
    assert_eq!(db.try_get(&[b'a', 0]).unwrap(), None);
    assert_eq!(db.try_get(&[b'a', 1]).unwrap(), Some(b"old".to_vec()));
    db.flush().unwrap(); // and the next flush after reopen does not collide with the compacted table
    db.put(b"z", b"1").unwrap();
    db.close().unwrap();
    let db = Db::open(&d, SyncPolicy::Never).unwrap();
    assert_eq!(db.try_get(b"after").unwrap(), Some(b"compaction".to_vec()));
    assert_eq!(db.try_get(b"z").unwrap(), Some(b"1".to_vec()));
    drop(db);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn compacting_a_fully_deleted_store_leaves_no_table() {
    let d = dir("t051-empty");
    let mut db = Db::open(&d, SyncPolicy::Never).unwrap();
    db.put(b"a", b"1").unwrap();
    db.flush().unwrap();
    db.delete(b"a").unwrap();
    db.flush().unwrap();
    db.compact().unwrap();
    assert_eq!(db.table_count(), 0);
    assert!(ssts(&d).is_empty());
    assert_eq!(db.scan_all(b"").unwrap(), vec![]);
    db.close().unwrap();
    let mut db = Db::open(&d, SyncPolicy::Never).unwrap();
    assert_eq!(db.try_get(b"a").unwrap(), None);
    db.put(b"b", b"2").unwrap();
    db.close().unwrap();
    let db = Db::open(&d, SyncPolicy::Never).unwrap();
    assert_eq!(db.try_get(b"b").unwrap(), Some(b"2".to_vec()));
    drop(db);
    fs::remove_dir_all(&d).unwrap();
}
