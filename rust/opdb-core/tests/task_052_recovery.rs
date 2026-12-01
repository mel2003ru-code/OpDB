use opdb_core::lsm::db::{CrashPoint, Db};
use opdb_core::lsm::SyncPolicy;
use opdb_core::{Error, Op};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "opdb-l11-{}-{}", std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

type Model = BTreeMap<Vec<u8>, Vec<u8>>;
const POINTS: [CrashPoint; 3] = [
    CrashPoint::AfterSstWritten,
    CrashPoint::AfterManifestWritten,
    CrashPoint::AfterOldFilesDeleted,
];

fn put(db: &mut Db, model: &mut Model, k: &[u8], v: &[u8]) {
    db.put(k, v).unwrap();
    model.insert(k.to_vec(), v.to_vec());
}
fn delete(db: &mut Db, model: &mut Model, k: &[u8]) {
    db.delete(k).unwrap();
    model.remove(k);
}
fn check(db: &Db, model: &Model) {
    assert_eq!(db.scan_all(b"").unwrap(),
        model.iter().map(|(k, v)| (k.clone(), v.clone())).collect::<Vec<_>>());
    for (k, v) in model {
        assert_eq!(db.try_get(k).unwrap().as_ref(), Some(v));
    }
    assert_eq!(db.try_get(b"missing").unwrap(), None);
}
fn names(xs: &[&str]) -> Vec<String> {
    xs.iter().map(|s| s.to_string()).collect()
}
fn continue_and_reopen(dir: &Temp, mut db: Db, mut model: Model) {
    check(&db, &model);
    put(&mut db, &mut model, b"after", b"recovered");
    db.flush().unwrap();
    db.close().unwrap();
    drop(db);
    let db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
    check(&db, &model);
    assert!(db.recovered_orphans().is_empty());
}

#[test]
fn flush_recovers_at_every_boundary() {
    for point in POINTS {
        let dir = Temp::new();
        let mut model = Model::new();
        let mut db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
        put(&mut db, &mut model, b"a", b"old");
        put(&mut db, &mut model, b"removed", b"old");
        db.flush().unwrap();
        put(&mut db, &mut model, b"a", b"new");
        put(&mut db, &mut model, b"empty", b"");
        delete(&mut db, &mut model, b"removed");
        check(&db, &model);
        db.set_crash_point(Some(point));
        assert!(matches!(db.flush(), Err(Error::Closed)), "{point:?}");
        assert!(matches!(db.put(b"missing", b"bad"), Err(Error::Closed)));
        drop(db);
        let db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
        let (count, removed) = match point {
            CrashPoint::AfterSstWritten => (1, names(&["sst-00000002.sst"])),
            CrashPoint::AfterManifestWritten => (2, names(&["wal-00000002.log"])),
            CrashPoint::AfterOldFilesDeleted => (2, vec![]),
        };
        assert_eq!(db.table_count(), count, "{point:?}");
        assert_eq!(db.recovered_orphans(), removed, "{point:?}");
        for name in removed { assert!(!dir.0.join(name).exists()); }
        assert_eq!(db.try_get(b"removed").unwrap(), None);
        continue_and_reopen(&dir, db, model);
    }
}

#[test]
fn compaction_recovers_at_every_boundary() {
    for point in POINTS {
        let dir = Temp::new();
        let mut model = Model::new();
        let mut db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
        put(&mut db, &mut model, b"a", b"old");
        put(&mut db, &mut model, b"deleted", b"old");
        db.flush().unwrap();
        put(&mut db, &mut model, b"a", b"new");
        delete(&mut db, &mut model, b"deleted");
        db.flush().unwrap();
        put(&mut db, &mut model, b"empty", b"");
        db.flush().unwrap();
        put(&mut db, &mut model, b"wal-only", b"live");
        check(&db, &model);
        db.set_crash_point(Some(point));
        assert!(matches!(db.compact(), Err(Error::Closed)), "{point:?}");
        assert!(matches!(db.put(b"missing", b"bad"), Err(Error::Closed)));
        drop(db);
        let db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
        let (count, removed) = match point {
            CrashPoint::AfterSstWritten => (3, names(&["sst-00000003-c.sst"])),
            CrashPoint::AfterManifestWritten => (1, names(&[
                "sst-00000001.sst", "sst-00000002.sst", "sst-00000003.sst"])),
            CrashPoint::AfterOldFilesDeleted => (1, vec![]),
        };
        assert_eq!(db.table_count(), count, "{point:?}");
        assert_eq!(db.recovered_orphans(), removed, "{point:?}");
        for name in removed { assert!(!dir.0.join(name).exists()); }
        assert_eq!(db.try_get(b"deleted").unwrap(), None);
        continue_and_reopen(&dir, db, model);
    }
}

#[test]
fn reports_only_successfully_removed_orphans_in_order() {
    let dir = Temp::new();
    let mut db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
    db.write_batch(&[Op::Put(b"key".to_vec(), b"value".to_vec())]).unwrap();
    db.flush().unwrap();
    db.close().unwrap();
    drop(db);
    for name in ["z.tmp", "sst-99999999.sst", "a.tmp", "wal-00000001.log"] {
        fs::write(dir.0.join(name), b"orphan").unwrap();
    }
    fs::write(dir.0.join("keep.txt"), b"keep").unwrap();
    fs::create_dir(dir.0.join("not-a-file.tmp")).unwrap();
    let db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
    assert_eq!(db.recovered_orphans(), names(&[
        "a.tmp", "sst-99999999.sst", "wal-00000001.log", "z.tmp"]));
    assert_eq!(db.try_get(b"key").unwrap(), Some(b"value".to_vec()));
    assert!(dir.0.join("sst-00000001.sst").exists());
    assert!(dir.0.join("keep.txt").exists());
    assert!(dir.0.join("not-a-file.tmp").is_dir());
}

#[test]
fn clearing_hook_allows_normal_flush() {
    let dir = Temp::new();
    let mut db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
    db.put(b"a", b"ok").unwrap();
    db.set_crash_point(Some(CrashPoint::AfterSstWritten));
    db.set_crash_point(None);
    db.flush().unwrap();
    db.close().unwrap();
    drop(db);
    let db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
    assert_eq!(db.try_get(b"a").unwrap(), Some(b"ok".to_vec()));
    assert_eq!(db.table_count(), 1);
    assert!(db.recovered_orphans().is_empty());
}

#[test]
fn empty_compaction_recovery_never_resurrects_deleted_values() {
    for point in POINTS {
        let dir = Temp::new();
        let mut db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
        db.put(b"gone", b"old").unwrap();
        db.flush().unwrap();
        db.delete(b"gone").unwrap();
        db.flush().unwrap();
        db.put(b"wal-only", b"live").unwrap();
        db.set_crash_point(Some(point));
        assert!(matches!(db.compact(), Err(Error::Closed)));
        assert!(matches!(Db::open(&dir.0, SyncPolicy::EveryBatch), Err(Error::Busy)));
        drop(db);
        let db = Db::open(&dir.0, SyncPolicy::EveryBatch).unwrap();
        let (count, removed) = match point {
            CrashPoint::AfterSstWritten => (2, vec![]),
            CrashPoint::AfterManifestWritten => (0, names(&["sst-00000001.sst", "sst-00000002.sst"])),
            CrashPoint::AfterOldFilesDeleted => (0, vec![]),
        };
        assert_eq!(db.table_count(), count);
        assert_eq!(db.recovered_orphans(), removed);
        assert_eq!(db.try_get(b"gone").unwrap(), None);
        let model = BTreeMap::from([(b"wal-only".to_vec(), b"live".to_vec())]);
        continue_and_reopen(&dir, db, model);
    }
}
