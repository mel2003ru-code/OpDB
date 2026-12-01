use opdb_core::lsm::{db::{CrashPoint,Db},SyncPolicy};
use opdb_core::Error;
use std::fs;
struct Temp(std::path::PathBuf);
impl Drop for Temp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
#[test]
fn interrupted_auto_compaction_preserves_acknowledged_binary_keys(){
 for (i,point) in [CrashPoint::AfterSstWritten,CrashPoint::AfterManifestWritten,CrashPoint::AfterOldFilesDeleted].into_iter().enumerate(){
  let t=Temp(std::env::temp_dir().join(format!("opdb-review-052-{}-{i}",std::process::id())));
  fs::create_dir(&t.0).unwrap();
  let mut db=Db::open(&t.0,SyncPolicy::EveryBatch).unwrap();
  db.put(b"",b"old").unwrap();db.put(&[255],b"gone").unwrap();db.flush().unwrap();
  db.put(b"",b"new").unwrap();db.delete(&[255]).unwrap();db.put(&[0,255],b"").unwrap();
  db.set_compaction_trigger(Some(2));db.set_crash_point(Some(point));
  assert!(matches!(db.flush(),Err(Error::Closed)));
  assert!(matches!(Db::open(&t.0,SyncPolicy::EveryBatch),Err(Error::Busy)));
  drop(db);
  let mut db=Db::open(&t.0,SyncPolicy::EveryBatch).unwrap();
  assert_eq!(db.scan_all(b"").unwrap(),vec![(vec![],b"new".to_vec()),(vec![0,255],vec![])]);
  assert_eq!(db.try_get(&[255]).unwrap(),None);
  db.put(b"after",b"ack").unwrap();db.flush().unwrap();db.compact().unwrap();
  db.close().unwrap();drop(db);
  let db=Db::open(&t.0,SyncPolicy::EveryBatch).unwrap();
  assert_eq!(db.scan_all(b"").unwrap(),vec![(vec![],b"new".to_vec()),(vec![0,255],vec![]),(b"after".to_vec(),b"ack".to_vec())]);
  assert!(db.recovered_orphans().is_empty());
 }
 println!("L11_INDEPENDENT_BINARY_RECOVERY_PASS");
}
