use opdb_core::lsm::db::Db;
use opdb_core::lsm::manifest::{read_manifest, write_manifest, ManifestEntry};
use opdb_core::lsm::SyncPolicy;
use opdb_core::{Error, Op};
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
        vec![b'k', b'a' + (self.next() % 8) as u8, (self.next() % 4) as u8]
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
    for first in b'a'..=b'h' {
        for second in 0..4u8 {
            let key = vec![b'k', first, second];
            assert_eq!(db.try_get(&key).unwrap(), model.get(&key).cloned());
        }
    }
    assert_eq!(db.try_get(b"never-written").unwrap(), None);
}

fn files(d: &PathBuf) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
    v.sort();
    v
}

#[test]
fn state_is_the_same_before_and_after_flush_and_reopen_for_20_seeds() {
    for seed in 1..=20u64 {
        let d = dir(&format!("t049-model-{seed}"));
        let mut rng = Lcg(seed);
        let mut model = Model::new();
        let mut db = Db::open(&d, SyncPolicy::Never).unwrap();
        for step in 0..90 {
            let batch = rng.batch();
            db.write_batch(&batch).unwrap();
            apply(&mut model, &batch);
            if step % 25 == 24 {
                db.flush().unwrap();
                check(&db, &model);
            }
            if rng.next() % 12 == 0 {
                db.close().unwrap();
                db = Db::open(&d, SyncPolicy::Never).unwrap();
                assert_eq!(db.torn_tail(), None);
            }
            check(&db, &model);
        }
        db.close().unwrap();
        let db = Db::open(&d, SyncPolicy::Never).unwrap();
        check(&db, &model);
        drop(db);
        fs::remove_dir_all(&d).unwrap();
    }
}

#[test]
fn a_flush_leaves_exactly_manifest_one_table_and_the_new_wal() {
    let d = dir("t049-files");
    let mut db = Db::open(&d, SyncPolicy::EveryBatch).unwrap();
    assert_eq!(files(&d), vec!["wal-00000001.log"]);
    db.put(b"a", b"1").unwrap();
    db.put(b"b", b"2").unwrap();
    db.flush().unwrap();
    assert_eq!(files(&d), vec!["MANIFEST", "sst-00000001.sst", "wal-00000002.log"]);
    assert_eq!(db.table_count(), 1);
    assert_eq!(db.try_get(b"a").unwrap(), Some(b"1".to_vec()));
    db.put(b"a", b"3").unwrap();
    db.delete(b"b").unwrap();
    db.flush().unwrap();
    assert_eq!(files(&d), vec!["MANIFEST", "sst-00000001.sst", "sst-00000002.sst", "wal-00000003.log"]);
    assert_eq!(db.try_get(b"a").unwrap(), Some(b"3".to_vec()));
    assert_eq!(db.try_get(b"b").unwrap(), None);
    db.close().unwrap();
    let db = Db::open(&d, SyncPolicy::EveryBatch).unwrap();
    assert_eq!(db.table_count(), 2);
    assert_eq!(db.scan_all(b"").unwrap(), vec![(b"a".to_vec(), b"3".to_vec())]);
    drop(db);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn flushing_an_empty_memtable_is_a_no_op() {
    let d = dir("t049-empty");
    let mut db = Db::open(&d, SyncPolicy::Never).unwrap();
    db.flush().unwrap();
    assert_eq!(files(&d), vec!["wal-00000001.log"]);
    db.put(b"a", b"1").unwrap();
    db.flush().unwrap();
    let before = files(&d);
    db.flush().unwrap();
    assert_eq!(files(&d), before);
    db.close().unwrap();
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn every_manifest_byte_flip_is_an_error_never_a_silently_different_state() {
    let src = dir("t049-manifest-src");
    let mut db = Db::open(&src, SyncPolicy::Never).unwrap();
    db.put(b"a", b"1").unwrap();
    db.flush().unwrap();
    db.put(b"b", b"2").unwrap();
    db.flush().unwrap();
    db.close().unwrap();
    let manifest = fs::read(src.join("MANIFEST")).unwrap();
    for i in 0..manifest.len() {
        let mut bad = manifest.clone();
        bad[i] ^= 0xFF;
        fs::write(src.join("MANIFEST"), &bad).unwrap();
        match Db::open(&src, SyncPolicy::Never) {
            Err(Error::Corrupt { .. }) | Err(Error::BadMagic) | Err(Error::UnsupportedVersion(_)) => {}
            other => panic!("byte {i}: damaged manifest was accepted ({:?})", other.map(|_| ())),
        }
    }
    fs::write(src.join("MANIFEST"), &manifest).unwrap();
    let db = Db::open(&src, SyncPolicy::Never).unwrap();
    assert_eq!(db.scan_all(b"").unwrap(), vec![(b"a".to_vec(), b"1".to_vec()), (b"b".to_vec(), b"2".to_vec())]);
    drop(db);
    fs::remove_dir_all(&src).unwrap();
}

#[test]
fn manifest_round_trip_and_missing_file() {
    let d = dir("t049-manifest");
    fs::create_dir_all(&d).unwrap();
    assert_eq!(read_manifest(&d).unwrap(), vec![]);
    let list = vec![
        ManifestEntry { name: "sst-00000001.sst".into(), level: 0, seq: 1 },
        ManifestEntry { name: "sst-00000007.sst".into(), level: 2, seq: 7 },
    ];
    write_manifest(&d, &list).unwrap();
    assert_eq!(read_manifest(&d).unwrap(), list);
    assert!(!d.join("MANIFEST.tmp").exists());
    let bad = vec![ManifestEntry { name: "../evil".into(), level: 0, seq: 1 }];
    assert!(matches!(write_manifest(&d, &bad), Err(Error::Io(_))));
    assert_eq!(read_manifest(&d).unwrap(), list);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn leftovers_of_a_crashed_flush_do_not_wedge_the_next_flush() {
    let d = dir("t049-orphans");
    let mut db = Db::open(&d, SyncPolicy::Never).unwrap();
    db.put(b"a", b"1").unwrap();
    db.close().unwrap();
    // a crash after the table was written but before the manifest, and a half-written temporary file
    fs::write(d.join("sst-00000001.sst"), b"garbage").unwrap();
    fs::write(d.join("sst-00000001.sst.tmp"), b"garbage").unwrap();
    let mut db = Db::open(&d, SyncPolicy::Never).unwrap();
    assert_eq!(db.try_get(b"a").unwrap(), Some(b"1".to_vec()));
    db.flush().unwrap();
    assert_eq!(db.try_get(b"a").unwrap(), Some(b"1".to_vec()));
    db.close().unwrap();
    assert_eq!(files(&d), vec!["MANIFEST", "sst-00000001.sst", "wal-00000002.log"]);
    fs::remove_dir_all(&d).unwrap();
}
