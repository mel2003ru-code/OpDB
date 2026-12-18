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
            "opdb-task107-{}-{}",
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
    for prefix in [
        b"".as_slice(),
        b"a",
        b"b",
        b"c",
        b"a\x00",
        b"\xff",
        b"missing",
    ] {
        let want = expected(model, prefix);
        assert_eq!(db.scan_all(prefix).unwrap(), want);
        assert_eq!(db.scan_limit(prefix, usize::MAX).unwrap(), want);
        for limit in [0, 1, 2, 3, 5, 7, 50] {
            assert_eq!(
                db.scan_limit(prefix, limit).unwrap(),
                want.iter().take(limit).cloned().collect::<Vec<_>>()
            );
        }
    }
    for (k, v) in model {
        assert_eq!(db.try_get(k).unwrap().as_ref(), Some(v), "key {:?}", k);
    }
    for k in [
        b"".as_slice(),
        b"a",
        b"a\x00",
        b"a\x01",
        b"b",
        b"b\x00",
        b"c",
        b"c\x00",
        b"\xff",
        b"missing",
        b"zzz",
    ] {
        assert_eq!(db.try_get(k).unwrap(), model.get(k).cloned(), "key {:?}", k);
    }
}

fn random(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *state >> 32
}

fn apply(db: &mut Db, model: &mut Model, ops: &[Op]) {
    db.write_batch(ops).unwrap();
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

/// Builds a batch whose keys are all distinct, so the oracle does not depend on
/// duplicate-key semantics within a single `write_batch` call.
fn mixed_batch(state: &mut u64, count: usize) -> Vec<Op> {
    let mut ops = Vec::with_capacity(count);
    let mut used: BTreeMap<Vec<u8>, ()> = BTreeMap::new();
    while ops.len() < count {
        let key = vec![
            b'a' + (random(state) % 3) as u8,
            (random(state) % 9) as u8,
        ];
        if used.insert(key.clone(), ()).is_some() {
            continue;
        }
        if random(state) % 3 == 0 {
            ops.push(Op::Delete(key));
        } else {
            let len = (random(state) % 9) as usize;
            let v = random(state).to_le_bytes()[..len].to_vec();
            ops.push(Op::Put(key, v));
        }
    }
    ops
}

fn run_boundary(point: CrashPoint, seed: u64) {
    let tmp = Temp::new();
    let mut state = seed;
    let mut model = Model::new();

    let mut db = Db::open(&tmp.0, SyncPolicy::EveryBatch).unwrap();

    // Generation 1: flushed table.
    let ops = mixed_batch(&mut state, 12);
    apply(&mut db, &mut model, &ops);
    db.flush().unwrap();
    check(&db, &model);

    // Generation 2: flushed table with overwrites and deletes of generation 1.
    let ops = mixed_batch(&mut state, 12);
    apply(&mut db, &mut model, &ops);
    db.flush().unwrap();
    check(&db, &model);

    // Live WAL: unflushed mixed writes on top of two table generations.
    let ops = mixed_batch(&mut state, 12);
    apply(&mut db, &mut model, &ops);
    check(&db, &model);

    // Snapshot the model as it stands before the injected flush, so the WAL
    // recovery path can be checked explicitly after reopening.
    let pre_crash = model.clone();

    // Inject the crash boundary on the next flush.
    db.set_crash_point(Some(point));
    let err = db.flush();
    assert!(
        matches!(err, Err(Error::Closed)),
        "flush must fail with the injected crash error at {:?}, got {:?}",
        point,
        err
    );

    // The handle must refuse subsequent writes after the injected failure.
    let put = db.put(b"a\x00", b"after-crash");
    assert!(
        matches!(put, Err(Error::Closed)),
        "put must be refused after crash at {:?}, got {:?}",
        point,
        put
    );
    let del = db.delete(b"a\x00");
    assert!(
        matches!(del, Err(Error::Closed)),
        "delete must be refused after crash at {:?}, got {:?}",
        point,
        del
    );
    let batch = db.write_batch(&[Op::Put(b"a\x01".to_vec(), b"after-crash".to_vec())]);
    assert!(
        matches!(batch, Err(Error::Closed)),
        "write_batch must be refused after crash at {:?}, got {:?}",
        point,
        batch
    );

    // Drop the handle without closing; reopen twice and verify the model.
    drop(db);
    let db = Db::open(&tmp.0, SyncPolicy::EveryBatch).unwrap();
    check(&db, &model);

    // Explicitly confirm the unflushed WAL entries were replayed: every key in
    // the pre-crash model is readable with its expected value, and the total
    // recovered key count matches the oracle.
    let recovered = db.scan_all(b"").unwrap();
    assert_eq!(
        recovered.len(),
        pre_crash.len(),
        "recovered key count must match the pre-crash model at {:?}",
        point
    );
    for (k, v) in &pre_crash {
        assert_eq!(
            db.try_get(k).unwrap().as_ref(),
            Some(v),
            "WAL replay lost key {:?} at {:?}",
            k,
            point
        );
    }
    drop(db);

    let mut db = Db::open(&tmp.0, SyncPolicy::EveryBatch).unwrap();
    check(&db, &model);

    // New acknowledged writes must survive another reopen.
    let ops = mixed_batch(&mut state, 10);
    apply(&mut db, &mut model, &ops);
    check(&db, &model);
    db.close().unwrap();
    drop(db);

    let db = Db::open(&tmp.0, SyncPolicy::EveryBatch).unwrap();
    check(&db, &model);
    drop(db);
}

#[test]
fn after_sst_written_boundary() {
    for seed in 1..=4u64 {
        run_boundary(CrashPoint::AfterSstWritten, seed);
    }
}

#[test]
fn after_manifest_written_boundary() {
    for seed in 1..=4u64 {
        run_boundary(CrashPoint::AfterManifestWritten, seed);
    }
}

#[test]
fn after_old_files_deleted_boundary() {
    for seed in 1..=4u64 {
        run_boundary(CrashPoint::AfterOldFilesDeleted, seed);
    }
}
