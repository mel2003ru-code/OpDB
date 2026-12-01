// Render the committed laboratory template in two modes and exercise both.
// A deliberate model fault must be caught by the same oracle as the real run.
mod positive {
// R-RUST-03: whole-LSM differential model. Substitute the four placeholders.
// INJECT_MODEL_FAULT=true must produce FAIL and a nonzero test exit.
use opdb_core::lsm::{db::{CrashPoint,Db},SyncPolicy};
use opdb_core::Op;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
const SEED:u64=719;
const OPS:u64=120;
const KEYS:usize=31;
const SHA:&str="template-fixture";
const INJECT_MODEL_FAULT:bool=false;
type Model=BTreeMap<Vec<u8>,Vec<u8>>;
struct Temp(PathBuf);
impl Drop for Temp {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
fn next(state:&mut u64)->u64 {
    *state=state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    *state>>32
}
fn expected(model:&Model,prefix:&[u8])->Vec<(Vec<u8>,Vec<u8>)> {
    model.iter().filter(|(k,_)|k.starts_with(prefix))
        .map(|(k,v)|(k.clone(),v.clone())).collect()
}
#[derive(Default)]
struct Stats {done:u64,batches:u64,flushes:u64,compactions:u64,reopens:u64,interruptions:u64}
fn run(stats:&mut Stats) {
    assert!(KEYS>0 && OPS>0);
    let p=std::env::temp_dir().join(format!("opdb-r03-template-{}-{SEED}-{INJECT_MODEL_FAULT}",std::process::id()));
    fs::create_dir(&p).expect("fresh directory");
    let dir=Temp(p);
    let mut state=SEED;
    let pool:Vec<Vec<u8>>=(0..KEYS).map(|i|{
        if i==0 {vec![]} else {
            let mut k=vec![(i%5) as u8]; k.extend_from_slice(&(i as u64).to_be_bytes()); k
        }
    }).collect();
    let mut db=Db::open(&dir.0,SyncPolicy::EveryBatch).unwrap();
    let mut model=Model::new();
    for step in 0..OPS {
        match next(&mut state)%12 {
            0=>{ db.flush().unwrap(); stats.flushes+=1; },
            1=>{ db.compact().unwrap(); stats.compactions+=1; },
            2=>{ drop(db); db=Db::open(&dir.0,SyncPolicy::EveryBatch).unwrap(); stats.reopens+=1; },
            3=>{ db.close().unwrap();drop(db);db=Db::open(&dir.0,SyncPolicy::EveryBatch).unwrap();stats.reopens+=1; },
            4=>{
                let points=[CrashPoint::AfterSstWritten,CrashPoint::AfterManifestWritten,CrashPoint::AfterOldFilesDeleted];
                db.set_crash_point(Some(points[(next(&mut state)%3)as usize]));
                match if next(&mut state)%2==0 {db.flush()} else {db.compact()} {
                    Ok(())=>{},
                    Err(opdb_core::Error::Closed)=>{stats.interruptions+=1;},
                    Err(e)=>panic!("unexpected persistence error {e:?}"),
                }
                drop(db);db=Db::open(&dir.0,SyncPolicy::EveryBatch).unwrap();stats.reopens+=1;
            },
            _=>{
                let mut ops=Vec::new();
                for _ in 0..1+next(&mut state)%5 {
                    let k=pool[(next(&mut state)%KEYS as u64)as usize].clone();
                    if next(&mut state)%3==0 {
                        model.remove(&k); ops.push(Op::Delete(k));
                    }else{
                        let n=(next(&mut state)%33)as usize;
                        let v:Vec<_>=(0..n).map(|_|next(&mut state)as u8).collect();
                        model.insert(k.clone(),v.clone());ops.push(Op::Put(k,v));
                    }
                }
                db.write_batch(&ops).unwrap();stats.batches+=1;
            }
        }
        if INJECT_MODEL_FAULT && step==OPS/2 {
            model.insert(b"__injected__".to_vec(),vec![1]);
        }
        for k in &pool {assert_eq!(db.try_get(k).unwrap().as_ref(),model.get(k),"seed {SEED} step {step} key {k:?}");}
        for prefix in [b"".as_slice(),b"\x00",b"\x01",b"\x04",b"\xff"] {
            let want=expected(&model,prefix);
            assert_eq!(db.scan_all(prefix).unwrap(),want,"R-RUST-03 model mismatch seed {SEED} step {step} prefix {prefix:?}");
            let limit=(next(&mut state)%9)as usize;
            assert_eq!(db.scan_limit(prefix,limit).unwrap(),want.into_iter().take(limit).collect::<Vec<_>>(),
                "seed {SEED} step {step} limit {limit}");
        }
        stats.done=step+1;
    }
    db.close().unwrap();
}
pub fn research_r_rust_03() {
    let mut stats=Stats::default();
    let outcome=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||run(&mut stats)));
    let result=if outcome.is_ok(){"PASS"}else{"FAIL"};
    println!("{{\"hypothesis\":\"R-RUST-03\",\"engine\":\"rust\",\"result\":\"{result}\",\"commit\":\"{SHA}\",\"seed\":{SEED},\"config\":{{\"ops\":{OPS},\"keys\":{KEYS},\"inject_model_fault\":{INJECT_MODEL_FAULT}}},\"evidence\":{{\"ops_done\":{},\"batches\":{},\"flushes\":{},\"compactions\":{},\"reopens\":{},\"interruptions\":{}}},\"command\":\"cargo test --offline --test research_r_rust_03 -- --nocapture (SEED={SEED}, OPS={OPS}, KEYS={KEYS})\",\"limits\":\"single process; simulated flush and compaction interruptions; independent BTreeMap; not power-loss proof\"}}",
        stats.done,stats.batches,stats.flushes,stats.compactions,stats.reopens,stats.interruptions);
    if let Err(cause) = outcome { std::panic::resume_unwind(cause); }
}

}
mod negative {
// R-RUST-03: whole-LSM differential model. Substitute the four placeholders.
// INJECT_MODEL_FAULT=true must produce FAIL and a nonzero test exit.
use opdb_core::lsm::{db::{CrashPoint,Db},SyncPolicy};
use opdb_core::Op;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
const SEED:u64=719;
const OPS:u64=120;
const KEYS:usize=31;
const SHA:&str="template-fixture";
const INJECT_MODEL_FAULT:bool=true;
type Model=BTreeMap<Vec<u8>,Vec<u8>>;
struct Temp(PathBuf);
impl Drop for Temp {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
fn next(state:&mut u64)->u64 {
    *state=state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    *state>>32
}
fn expected(model:&Model,prefix:&[u8])->Vec<(Vec<u8>,Vec<u8>)> {
    model.iter().filter(|(k,_)|k.starts_with(prefix))
        .map(|(k,v)|(k.clone(),v.clone())).collect()
}
#[derive(Default)]
struct Stats {done:u64,batches:u64,flushes:u64,compactions:u64,reopens:u64,interruptions:u64}
fn run(stats:&mut Stats) {
    assert!(KEYS>0 && OPS>0);
    let p=std::env::temp_dir().join(format!("opdb-r03-template-{}-{SEED}-{INJECT_MODEL_FAULT}",std::process::id()));
    fs::create_dir(&p).expect("fresh directory");
    let dir=Temp(p);
    let mut state=SEED;
    let pool:Vec<Vec<u8>>=(0..KEYS).map(|i|{
        if i==0 {vec![]} else {
            let mut k=vec![(i%5) as u8]; k.extend_from_slice(&(i as u64).to_be_bytes()); k
        }
    }).collect();
    let mut db=Db::open(&dir.0,SyncPolicy::EveryBatch).unwrap();
    let mut model=Model::new();
    for step in 0..OPS {
        match next(&mut state)%12 {
            0=>{ db.flush().unwrap(); stats.flushes+=1; },
            1=>{ db.compact().unwrap(); stats.compactions+=1; },
            2=>{ drop(db); db=Db::open(&dir.0,SyncPolicy::EveryBatch).unwrap(); stats.reopens+=1; },
            3=>{ db.close().unwrap();drop(db);db=Db::open(&dir.0,SyncPolicy::EveryBatch).unwrap();stats.reopens+=1; },
            4=>{
                let points=[CrashPoint::AfterSstWritten,CrashPoint::AfterManifestWritten,CrashPoint::AfterOldFilesDeleted];
                db.set_crash_point(Some(points[(next(&mut state)%3)as usize]));
                match if next(&mut state)%2==0 {db.flush()} else {db.compact()} {
                    Ok(())=>{},
                    Err(opdb_core::Error::Closed)=>{stats.interruptions+=1;},
                    Err(e)=>panic!("unexpected persistence error {e:?}"),
                }
                drop(db);db=Db::open(&dir.0,SyncPolicy::EveryBatch).unwrap();stats.reopens+=1;
            },
            _=>{
                let mut ops=Vec::new();
                for _ in 0..1+next(&mut state)%5 {
                    let k=pool[(next(&mut state)%KEYS as u64)as usize].clone();
                    if next(&mut state)%3==0 {
                        model.remove(&k); ops.push(Op::Delete(k));
                    }else{
                        let n=(next(&mut state)%33)as usize;
                        let v:Vec<_>=(0..n).map(|_|next(&mut state)as u8).collect();
                        model.insert(k.clone(),v.clone());ops.push(Op::Put(k,v));
                    }
                }
                db.write_batch(&ops).unwrap();stats.batches+=1;
            }
        }
        if INJECT_MODEL_FAULT && step==OPS/2 {
            model.insert(b"__injected__".to_vec(),vec![1]);
        }
        for k in &pool {assert_eq!(db.try_get(k).unwrap().as_ref(),model.get(k),"seed {SEED} step {step} key {k:?}");}
        for prefix in [b"".as_slice(),b"\x00",b"\x01",b"\x04",b"\xff"] {
            let want=expected(&model,prefix);
            assert_eq!(db.scan_all(prefix).unwrap(),want,"R-RUST-03 model mismatch seed {SEED} step {step} prefix {prefix:?}");
            let limit=(next(&mut state)%9)as usize;
            assert_eq!(db.scan_limit(prefix,limit).unwrap(),want.into_iter().take(limit).collect::<Vec<_>>(),
                "seed {SEED} step {step} limit {limit}");
        }
        stats.done=step+1;
    }
    db.close().unwrap();
}
pub fn research_r_rust_03() {
    let mut stats=Stats::default();
    let outcome=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||run(&mut stats)));
    let result=if outcome.is_ok(){"PASS"}else{"FAIL"};
    println!("{{\"hypothesis\":\"R-RUST-03\",\"engine\":\"rust\",\"result\":\"{result}\",\"commit\":\"{SHA}\",\"seed\":{SEED},\"config\":{{\"ops\":{OPS},\"keys\":{KEYS},\"inject_model_fault\":{INJECT_MODEL_FAULT}}},\"evidence\":{{\"ops_done\":{},\"batches\":{},\"flushes\":{},\"compactions\":{},\"reopens\":{},\"interruptions\":{}}},\"command\":\"cargo test --offline --test research_r_rust_03 -- --nocapture (SEED={SEED}, OPS={OPS}, KEYS={KEYS})\",\"limits\":\"single process; simulated flush and compaction interruptions; independent BTreeMap; not power-loss proof\"}}",
        stats.done,stats.batches,stats.flushes,stats.compactions,stats.reopens,stats.interruptions);
    if let Err(cause) = outcome { std::panic::resume_unwind(cause); }
}

}
#[test]
fn template_positive_control() {
    positive::research_r_rust_03();
}
#[test]
fn template_negative_control() {
    let cause=std::panic::catch_unwind(negative::research_r_rust_03)
        .expect_err("deliberate mismatch was not rejected");
    let message=cause.downcast_ref::<String>().expect("unexpected panic type");
    assert!(message.contains("R-RUST-03 model mismatch seed 719 step 60"),
        "negative control failed for the wrong reason: {message}");
}
#[test]
fn template_fixtures_match_committed_source() {
    let tpl=include_str!("../../../research/rust/r_rust_03.rs.tmpl");
    let source=include_str!("task_062_research_template.rs");
    for inject in [false,true] {
        let expected=tpl.replace("__SEED__","719")
            .replace("__OPS__","120").replace("__KEYS__","31")
            .replace("__SHA__","template-fixture")
            .replace("const INJECT_MODEL_FAULT:bool=false;",
                &format!("const INJECT_MODEL_FAULT:bool={inject};"))
            .replace("//!","//")
            .replace("#[test]\nfn research_r_rust_03()","pub fn research_r_rust_03()");
        let name=if inject{"negative"}else{"positive"};
        let start=format!("mod {name} {{\n");
        assert!(source.contains(&format!("{start}{expected}\n}}")),"stale {name} template fixture");
    }
}
