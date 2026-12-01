use opdb_core::lsm::{db::Db,SyncPolicy};
use opdb_core::Error;
use std::{fs,path::PathBuf,process::Command,sync::{Mutex,atomic::{AtomicU64,Ordering}}};

static NEXT:AtomicU64=AtomicU64::new(0);
static GUARD:Mutex<()>=Mutex::new(());
struct Temp(PathBuf);
impl Temp {
 fn new()->Self{
  let p=std::env::temp_dir().join(format!("opdb-exclusive-lsm-{}-{}",std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)));
  fs::create_dir(&p).unwrap();Self(p)
 }
}
impl Drop for Temp {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}

fn snapshot(dir:&std::path::Path)->Vec<(String,Vec<u8>)>{
 let mut files:Vec<_>=fs::read_dir(dir).unwrap().map(|e|{
  let e=e.unwrap();(e.file_name().into_string().unwrap(),fs::read(e.path()).unwrap())
 }).collect();
 files.sort();files
}

#[test]
fn second_handle_cannot_replay_or_cleanup_during_rotation(){
 let _guard=GUARD.lock().unwrap();
 let tmp=Temp::new();let dir=tmp.0.join("db");
 let mut first=Db::open(&dir,SyncPolicy::EveryBatch).unwrap();
 first.put(b"a",b"old").unwrap();
 for i in 0..3{
  if i>0 {first.put(b"a",&[i]).unwrap();first.flush().unwrap();}
  let before=snapshot(&dir);
  assert!(matches!(Db::open(&dir,SyncPolicy::Never),Err(Error::Busy)));
  assert_eq!(snapshot(&dir),before);
 }
 first.compact().unwrap();
 assert!(matches!(Db::open(&dir,SyncPolicy::EveryBatch),Err(Error::Busy)));
 first.close().unwrap();
 let second=Db::open(&dir,SyncPolicy::EveryBatch).unwrap();
 assert_eq!(second.scan_all(b"").unwrap(),vec![(b"a".to_vec(),vec![2])]);
 drop(second);
 assert!(Db::open(&dir,SyncPolicy::Never).is_ok());
}

#[test]
fn child_probe(){
 let Some(dir)=std::env::var_os("OPDB_LSM_LOCK_CHILD") else {return;};
 assert!(matches!(Db::open(PathBuf::from(dir),SyncPolicy::EveryBatch),Err(Error::Busy)));
 println!("LSM_CHILD_BUSY");
}

#[test]
fn independent_process_and_alias_rejected(){
 let _guard=GUARD.lock().unwrap();
 let tmp=Temp::new();let dir=tmp.0.join("db");
 let mut first=Db::open(&dir,SyncPolicy::EveryBatch).unwrap();
 first.put(b"k",b"ack").unwrap();first.flush().unwrap();
 let before=snapshot(&dir);
 let output=Command::new(std::env::current_exe().unwrap())
  .args(["--exact","child_probe","--nocapture"])
  .env("OPDB_LSM_LOCK_CHILD",&dir).output().unwrap();
 assert!(output.status.success() && String::from_utf8_lossy(&output.stdout).contains("LSM_CHILD_BUSY"),
  "child output: {:?}",output);
 #[cfg(unix)]
 {
  let alias=tmp.0.join("alias");std::os::unix::fs::symlink(&dir,&alias).unwrap();
  assert!(matches!(Db::open(alias,SyncPolicy::Never),Err(Error::Busy)));
 }
 assert_eq!(snapshot(&dir),before);
 drop(first);
 let db=Db::open(&dir,SyncPolicy::EveryBatch).unwrap();
 assert_eq!(db.try_get(b"k").unwrap(),Some(b"ack".to_vec()));
}

#[test]
fn failed_open_releases_lock(){
 let _guard=GUARD.lock().unwrap();
 let tmp=Temp::new();let dir=tmp.0.join("db");fs::create_dir(&dir).unwrap();
 fs::write(dir.join("MANIFEST"),b"bad").unwrap();
 assert!(matches!(Db::open(&dir,SyncPolicy::EveryBatch),Err(Error::BadMagic)));
 fs::remove_file(dir.join("MANIFEST")).unwrap();
 let mut db=Db::open(&dir,SyncPolicy::EveryBatch).unwrap();
 db.put(b"a",b"works").unwrap();
 db.close().unwrap();
 let db=Db::open(&dir,SyncPolicy::EveryBatch).unwrap();
 assert_eq!(db.try_get(b"a").unwrap(),Some(b"works".to_vec()));
}
