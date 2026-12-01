use opdb_core::lsm::{db::Db, SyncPolicy};
use opdb_core::Op;
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!("opdb-l12-{}-{}",
            std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}
type Model = BTreeMap<Vec<u8>, Vec<u8>>;
fn expected(model: &Model, prefix: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    model.iter().filter(|(k, _)| k.starts_with(prefix))
        .map(|(k,v)| (k.clone(),v.clone())).collect()
}
fn check(db: &Db, model: &Model) {
    for prefix in [b"".as_slice(), b"a", b"b", b"a\x00", b"\xff", b"missing"] {
        let want = expected(model, prefix);
        assert_eq!(db.scan_all(prefix).unwrap(), want);
        assert_eq!(db.scan_limit(prefix, usize::MAX).unwrap(), want);
        for limit in [0,1,3,7,50] {
            assert_eq!(db.scan_limit(prefix,limit).unwrap(),
                want.iter().take(limit).cloned().collect::<Vec<_>>());
        }
    }
}
fn random(state: &mut u64) -> u64 {
    *state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    *state >> 32
}
#[test]
fn scans_match_model_for_twenty_seeds() {
    for seed in 1..=20u64 {
        let tmp = Temp::new();
        let mut db = Db::open(&tmp.0, SyncPolicy::EveryBatch).unwrap();
        let mut model = Model::new();
        let mut state = seed;
        for step in 0..80 {
            let mut ops = Vec::new();
            for _ in 0..3 {
                let key = vec![b'a'+(random(&mut state)%3) as u8,
                    (random(&mut state)%13) as u8];
                if random(&mut state)%3==0 {
                    model.remove(&key);
                    ops.push(Op::Delete(key));
                } else {
                    let v = random(&mut state).to_le_bytes()[..(random(&mut state)%9) as usize].to_vec();
                    model.insert(key.clone(),v.clone());
                    ops.push(Op::Put(key,v));
                }
            }
            db.write_batch(&ops).unwrap();
            if step%8==7 { db.flush().unwrap(); }
            if step%24==23 { db.compact().unwrap(); }
            if step%19==18 {
                db.close().unwrap();
                drop(db);
                db = Db::open(&tmp.0, SyncPolicy::EveryBatch).unwrap();
            }
            check(&db,&model);
        }
        db.close().unwrap();
    }
}
#[test]
fn empty_and_ff_keys_and_rewritten_tombstones() {
    let tmp=Temp::new();
    let mut db=Db::open(&tmp.0,SyncPolicy::EveryBatch).unwrap();
    db.put(b"",b"empty key").unwrap();
    db.put(b"\xff",b"old").unwrap();
    db.put(b"\xff\xff",b"last").unwrap();
    db.flush().unwrap();
    db.delete(b"\xff").unwrap();
    db.flush().unwrap();
    db.put(b"\xff",b"new").unwrap();
    assert_eq!(db.scan_limit(b"\xff",1).unwrap(),vec![(vec![255],b"new".to_vec())]);
    assert_eq!(db.scan_all(b"\xff").unwrap(),vec![
        (vec![255],b"new".to_vec()),(vec![255,255],b"last".to_vec())]);
    assert_eq!(db.scan_limit(b"",1).unwrap(),vec![(vec![],b"empty key".to_vec())]);
}
#[test]
fn limited_scan_does_not_read_later_corrupt_block() {
    let tmp=Temp::new();
    let mut db=Db::open(&tmp.0,SyncPolicy::EveryBatch).unwrap();
    for i in 0..8u8 { db.put(&[b'a',i],&vec![i;3000]).unwrap(); }
    db.flush().unwrap();
    let path=tmp.0.join("sst-00000001.sst");
    let mut f=OpenOptions::new().read(true).write(true).open(path).unwrap();
    // Exactly one 3015-byte encoded entry/block; corrupt the fifth block.
    let at=4*3015+20;
    f.seek(SeekFrom::Start(at)).unwrap();
    let mut b=[0]; f.read_exact(&mut b).unwrap(); b[0]^=1;
    f.seek(SeekFrom::Start(at)).unwrap(); f.write_all(&b).unwrap(); f.sync_all().unwrap();
    assert_eq!(db.scan_limit(b"a",0).unwrap(),vec![]);
    assert_eq!(db.scan_limit(b"a",1).unwrap(),vec![(vec![b'a',0],vec![0;3000])]);
    assert!(db.scan_all(b"a").is_err());
}

#[test]
fn limited_scan_does_not_read_an_entirely_later_table() {
    let tmp=Temp::new();
    let mut db=Db::open(&tmp.0,SyncPolicy::EveryBatch).unwrap();
    db.put(b"a",b"first").unwrap();
    db.flush().unwrap();
    db.put(b"z",&vec![9;3000]).unwrap();
    db.flush().unwrap();
    let path=tmp.0.join("sst-00000002.sst");
    let mut f=OpenOptions::new().read(true).write(true).open(path).unwrap();
    f.seek(SeekFrom::Start(20)).unwrap();
    let mut b=[0]; f.read_exact(&mut b).unwrap(); b[0]^=1;
    f.seek(SeekFrom::Start(20)).unwrap(); f.write_all(&b).unwrap(); f.sync_all().unwrap();
    assert_eq!(db.scan_limit(b"",1).unwrap(),vec![(b"a".to_vec(),b"first".to_vec())]);
    assert!(db.scan_all(b"").is_err());
}

#[test]
fn deleted_keys_do_not_consume_limit_and_cross_block_prefix_works() {
    let tmp=Temp::new();
    let mut db=Db::open(&tmp.0,SyncPolicy::EveryBatch).unwrap();
    for i in 0..8u8 { db.put(&[b'p',i],&vec![i;3000]).unwrap(); }
    db.put(b"q",b"outside").unwrap();
    db.flush().unwrap();
    for i in 0..5u8 {db.delete(&[b'p',i]).unwrap();}
    db.flush().unwrap();
    db.delete(&[b'p',5]).unwrap();
    db.put(&[b'p',6],b"new").unwrap();
    assert_eq!(db.scan_limit(b"p",1).unwrap(),vec![(vec![b'p',6],b"new".to_vec())]);
    assert_eq!(db.scan_limit(b"p",2).unwrap(),vec![(vec![b'p',6],b"new".to_vec()),(vec![b'p',7],vec![7;3000])]);
    assert_eq!(db.scan_limit(&[b'p',5],10).unwrap(),vec![]);
    assert_eq!(db.scan_limit(b"p",usize::MAX).unwrap(),db.scan_all(b"p").unwrap());
}
