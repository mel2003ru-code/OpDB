#[path = "../examples/lsm_bulk.rs"]
mod bulk;
use opdb_core::lsm::{db::Db, SyncPolicy};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new()->Self {
        let p=std::env::temp_dir().join(format!("opdb-l15-{}-{}",
            std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)));
        fs::create_dir(&p).unwrap(); Self(p)
    }
}
impl Drop for Temp { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }

#[test]
fn bulk_verifies_two_thousand_rows_after_reopen() {
    let dir=Temp::new();
    let rows:Vec<_>=(0..2000u32).map(|i|(i.to_be_bytes().to_vec(),
        i.wrapping_mul(12345).to_le_bytes().repeat(32))).collect();
    let path=dir.0.join("db");
    let report=bulk::run(&rows,&path,127,SyncPolicy::EveryBatch).unwrap();
    assert!(report.verified);
    assert_eq!(report.rows,2000); assert_eq!(report.distinct_keys,2000);
    let db=Db::open(&path,SyncPolicy::EveryBatch).unwrap();
    assert_eq!(db.scan_all(b"").unwrap(),rows);
    assert!(bulk::run(&rows,&path,127,SyncPolicy::EveryBatch).is_err());
}
#[test]
fn parser_and_duplicates_and_zero_batch() {
    let dir=Temp::new();
    let path=dir.0.join("rows.txt");
    fs::write(&path,b"00 0102\n00 FF\n 00\nff \n").unwrap();
    let rows=bulk::read_rows(&path).unwrap();
    assert_eq!(rows,vec![(vec![0],vec![1,2]),(vec![0],vec![255]),(vec![],vec![0]),(vec![255],vec![])]);
    assert!(bulk::run(&rows,&dir.0.join("bad"),0,SyncPolicy::EveryBatch).is_err());
    let report=bulk::run(&rows,&dir.0.join("db"),2,SyncPolicy::EveryBatch).unwrap();
    assert!(report.verified);
    assert_eq!(report.distinct_keys,3);
    fs::write(&path,b"zz 00\n").unwrap();
    assert!(bulk::read_rows(&path).is_err());
}

#[test]
fn all_policies_verify_and_flush_large_values() {
    let dir=Temp::new();
    let rows:Vec<_>=(0..1800u32).map(|i|(i.to_be_bytes().to_vec(),
        vec![(i%251) as u8;3000])).collect();
    for (i,policy) in [SyncPolicy::EveryBatch,SyncPolicy::OnClose,SyncPolicy::Never].into_iter().enumerate(){
        let path=dir.0.join(format!("policy-{i}"));
        let report=bulk::run(&rows,&path,173,policy).unwrap();
        assert!(report.verified);assert_eq!(report.distinct_keys,rows.len());
        let db=Db::open(&path,policy).unwrap();
        assert!(db.table_count()>0);
        assert_eq!(db.scan_all(b"").unwrap(),rows);
    }
}
