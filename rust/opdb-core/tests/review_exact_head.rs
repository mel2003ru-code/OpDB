use opdb_core::lsm::{db::Db,SyncPolicy};
use opdb_core::Error;
use std::{fs,path::PathBuf};
use std::sync::atomic::{AtomicU64,Ordering};
static N:AtomicU64=AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
 fn new()->Self{
 let p=std::env::temp_dir().join(format!("opdb-review-057-{}-{}",std::process::id(),N.fetch_add(1,Ordering::Relaxed)));
 fs::create_dir(&p).unwrap(); Self(p)
 }
}
impl Drop for Temp {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
#[test]
fn successful_empty_compaction_retires_multiple_stale_logs(){
 let t=Temp::new();
 let mut db=Db::open(&t.0,SyncPolicy::EveryBatch).unwrap();
 db.put(b"\xff",b"old").unwrap();
 let p1=t.0.join("wal-00000001.log"); let old1=fs::read(&p1).unwrap();
 db.flush().unwrap();
 db.put(b"",b"old empty key").unwrap();
 let p2=t.0.join("wal-00000002.log");let old2=fs::read(&p2).unwrap();
 db.flush().unwrap();
 db.delete(b"\xff").unwrap();db.delete(b"").unwrap();db.flush().unwrap();
 db.put(b"live",b"unflushed").unwrap();
 fs::write(&p1,old1).unwrap();fs::write(&p2,old2).unwrap();
 db.compact().unwrap();assert_eq!(db.table_count(),0);
 assert!(!p1.exists()&&!p2.exists());drop(db);
 let db=Db::open(&t.0,SyncPolicy::EveryBatch).unwrap();
 assert_eq!(db.scan_all(b"").unwrap(),vec![(b"live".to_vec(),b"unflushed".to_vec())]);
}
#[test]
fn real_manifest_temp_io_failure_retains_acknowledged_values(){
 let t=Temp::new();
 let mut db=Db::open(&t.0,SyncPolicy::EveryBatch).unwrap();
 db.put(b"base",b"stable").unwrap();db.flush().unwrap();
 db.put(b"base",b"latest").unwrap();db.put(b"extra",b"ack").unwrap();
 let tmp=t.0.join("MANIFEST.tmp");fs::create_dir(&tmp).unwrap();
 assert!(matches!(db.flush(),Err(Error::Io(_))));
 assert!(matches!(db.put(b"bad",b"no"),Err(Error::Closed)));
 assert!(t.0.join("wal-00000002.log").exists());
 assert!(t.0.join("sst-00000002.sst").exists());
 drop(db);fs::remove_dir(&tmp).unwrap();
 let mut db=Db::open(&t.0,SyncPolicy::EveryBatch).unwrap();
 assert_eq!(db.scan_all(b"").unwrap(),vec![(b"base".to_vec(),b"latest".to_vec()),(b"extra".to_vec(),b"ack".to_vec())]);
 db.put(b"next",b"ok").unwrap();db.close().unwrap();drop(db);
 let db=Db::open(&t.0,SyncPolicy::EveryBatch).unwrap();
 assert_eq!(db.try_get(b"next").unwrap(),Some(b"ok".to_vec()));
}
