use opdb_core::lsm::{db::{CrashPoint, Db}, SyncPolicy};
use opdb_core::Op;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p=std::env::temp_dir().join(format!("opdb-r03-{}-{}",
            std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)));
        fs::create_dir(&p).unwrap(); Self(p)
    }
}
impl Drop for Temp { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }
type Model = BTreeMap<Vec<u8>, Vec<u8>>;
fn next(s:&mut u64)->u64 {
    *s=s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    *s>>32
}
fn oracle(m:&Model,prefix:&[u8])->Vec<(Vec<u8>,Vec<u8>)> {
    m.iter().filter(|(k,_)|k.starts_with(prefix)).map(|(k,v)|(k.clone(),v.clone())).collect()
}
fn mismatch(expected:&[(Vec<u8>,Vec<u8>)], actual:&[(Vec<u8>,Vec<u8>)])->bool {
    expected != actual
}
#[test]
fn oracle_rejects_deliberately_wrong_results() {
    let want=vec![(vec![0],vec![1]),(vec![255],vec![])];
    assert!(!mismatch(&want,&want));
    assert!(mismatch(&want,&want[..1]));
    let mut bad=want.clone(); bad[0].1[0]^=1;
    assert!(mismatch(&want,&bad));
    bad=want.clone(); bad.swap(0,1);
    assert!(mismatch(&want,&bad));
}
#[test]
fn model_fuzz() {
    let seed_start=std::env::var("OPDB_FUZZ_SEED").ok()
        .map(|s|s.parse::<u64>().expect("invalid seed")).unwrap_or(1);
    let count=std::env::var("OPDB_FUZZ_COUNT").ok()
        .map(|s|s.parse::<u64>().expect("invalid count")).unwrap_or(20);
    assert!((1..=1000).contains(&count));
    for n in 0..count {
        let seed=seed_start.checked_add(n).expect("seed overflow");
        let mut state=seed; let dir=Temp::new(); let mut model=Model::new();
        let mut db=Db::open(&dir.0,SyncPolicy::EveryBatch).unwrap();
        for step in 0..150 {
            match next(&mut state)%12 {
                0=>{ db.flush().unwrap(); },
                1=>{ db.compact().unwrap(); },
                2=>{ drop(db); db=Db::open(&dir.0,SyncPolicy::EveryBatch).unwrap(); },
                3=>{ db.close().unwrap(); drop(db); db=Db::open(&dir.0,SyncPolicy::EveryBatch).unwrap(); },
                4=>{
                    let points=[CrashPoint::AfterSstWritten,CrashPoint::AfterManifestWritten,CrashPoint::AfterOldFilesDeleted];
                    db.set_crash_point(Some(points[(next(&mut state)%3)as usize]));
                    let result=if next(&mut state)%2==0 {db.flush()} else {db.compact()};
                    assert!(result.is_ok() || matches!(result,Err(opdb_core::Error::Closed)),"seed {seed} step {step}");
                    drop(db); db=Db::open(&dir.0,SyncPolicy::EveryBatch).unwrap();
                },
                _=>{
                    let mut ops=Vec::new();
                    for _ in 0..1+next(&mut state)%5 {
                        let k=match next(&mut state)%8 {
                            0=>vec![],1=>vec![255],_=>vec![(next(&mut state)%5)as u8,(next(&mut state)%11)as u8],
                        };
                        if next(&mut state)%3==0 {
                            model.remove(&k); ops.push(Op::Delete(k));
                        }else{
                            let value=next(&mut state).to_le_bytes()[..(next(&mut state)%9)as usize].to_vec();
                            model.insert(k.clone(),value.clone()); ops.push(Op::Put(k,value));
                        }
                    }
                    db.write_batch(&ops).unwrap_or_else(|e|panic!("seed {seed} step {step}: {e:?}"));
                }
            }
            for prefix in [b"".as_slice(),b"\x00",b"\xff",b"\x00\x01",b"\xfe"] {
                let want=oracle(&model,prefix);
                let actual=db.scan_all(prefix).unwrap();
                assert!(!mismatch(&want,&actual),"seed {seed} step {step} prefix {prefix:?}");
                let limit=(next(&mut state)%8)as usize;
                assert_eq!(db.scan_limit(prefix,limit).unwrap(),want.into_iter().take(limit).collect::<Vec<_>>(),
                    "seed {seed} step {step} limit {limit}");
            }
            for (k,v) in &model { assert_eq!(db.try_get(k).unwrap().as_ref(),Some(v),"seed {seed} step {step}"); }
            assert_eq!(db.try_get(b"not-generated").unwrap(),None);
        }
        db.close().unwrap();
        eprintln!("R-RUST-03 seed={seed} steps=150 PASS");
    }
}
