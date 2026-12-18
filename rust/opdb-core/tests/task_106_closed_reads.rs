use opdb_core::lsm::{db::Db, SyncPolicy};
use opdb_core::Op;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "opdb-t106-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

type Model = BTreeMap<Vec<u8>, Vec<u8>>;

fn expected(model: &Model, prefix: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    model
        .iter()
        .filter(|(k, _)| k.starts_with(prefix))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

fn check(db: &Db, model: &Model) {
    for prefix in [b"".as_slice(), b"a", b"b", b"a\x00", b"\xff", b"missing"] {
        let want = expected(model, prefix);
        assert_eq!(db.scan_all(prefix).unwrap(), want);
        assert_eq!(db.scan_limit(prefix, usize::MAX).unwrap(), want);
        for limit in [0, 1, 3, 7, 50] {
            assert_eq!(
                db.scan_limit(prefix, limit).unwrap(),
                want.iter().take(limit).cloned().collect::<Vec<_>>()
            );
        }
    }
    for (k, v) in model {
        assert_eq!(db.try_get(k).unwrap(), Some(v.clone()));
    }
    assert_eq!(db.try_get(b"absent").unwrap(), None);
}

fn assert_closed(db: &Db) {
    assert!(matches!(db.try_get(b"a"), Err(opdb_core::Error::Closed)));
    assert!(matches!(db.scan_all(b""), Err(opdb_core::Error::Closed)));
    assert!(matches!(db.scan_all(b"a"), Err(opdb_core::Error::Closed)));
    assert!(matches!(db.scan_limit(b"", 0), Err(opdb_core::Error::Closed)));
    assert!(matches!(db.scan_limit(b"a", 0), Err(opdb_core::Error::Closed)));
    assert!(matches!(db.scan_limit(b"", 5), Err(opdb_core::Error::Closed)));
    assert!(matches!(db.scan_limit(b"a", 5), Err(opdb_core::Error::Closed)));
}

#[test]
fn closed_handle_does_not_read_after_new_owner() {
    let tmp = Temp::new();
    let mut model = Model::new();

    let mut old = Db::open(&tmp.0, SyncPolicy::EveryBatch).unwrap();
    for (k, v) in [
        (b"a1".as_slice(), b"one".as_slice()),
        (b"a2".as_slice(), b"two".as_slice()),
        (b"b1".as_slice(), b"three".as_slice()),
    ] {
        old.put(k, v).unwrap();
        model.insert(k.to_vec(), v.to_vec());
    }
    old.flush().unwrap();
    check(&old, &model);
    old.close().unwrap();
    assert_closed(&old);

    let mut new = Db::open(&tmp.0, SyncPolicy::EveryBatch).unwrap();
    check(&new, &model);

    let mut ops = Vec::new();
    for (k, v) in [
        (b"a1".as_slice(), b"ONE".as_slice()),
        (b"a3".as_slice(), b"four".as_slice()),
        (b"b1".as_slice(), b"THREE".as_slice()),
    ] {
        ops.push(Op::Put(k.to_vec(), v.to_vec()));
        model.insert(k.to_vec(), v.to_vec());
    }
    ops.push(Op::Delete(b"a2".to_vec()));
    model.remove(b"a2".as_slice());
    new.write_batch(&ops).unwrap();
    new.flush().unwrap();
    new.compact().unwrap();

    assert_closed(&old);
    check(&new, &model);

    new.close().unwrap();
    assert_closed(&new);

    let mut reopened = Db::open(&tmp.0, SyncPolicy::EveryBatch).unwrap();
    check(&reopened, &model);
    assert_closed(&old);
    reopened.close().unwrap();
}
