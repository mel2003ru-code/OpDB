use opdb_core::lsm::{db::Db,SyncPolicy};
use opdb_core::Error;
use std::{fs,path::PathBuf,process::{Child,Command,Stdio},io::{BufRead,BufReader,Write},time::Duration};

struct Guard(Child);
impl Drop for Guard{fn drop(&mut self){let _=self.0.kill();let _=self.0.wait();}}

#[test]
fn lock_released_after_kill_and_ack_survives(){
 if let Some(dir)=std::env::var_os("OPDB_REVIEW_LOCK_DIR"){
  let mut db=Db::open(PathBuf::from(dir),SyncPolicy::EveryBatch).unwrap();
  db.put(b"ack",b"confirmed").unwrap();db.flush().unwrap();
  db.put(b"wal",b"confirmed too").unwrap();
  println!("\nLOCKED_ACK");std::io::stdout().flush().unwrap();
  loop {std::thread::park();}
 }
 let dir=std::env::temp_dir().join(format!("opdb-review-060-{}",std::process::id()));
 fs::create_dir(&dir).unwrap();
 let mut child=Guard(Command::new(std::env::current_exe().unwrap())
  .args(["--exact","lock_released_after_kill_and_ack_survives","--nocapture"])
  .env("OPDB_REVIEW_LOCK_DIR",&dir).stdout(Stdio::piped()).spawn().unwrap());
 let stdout=child.0.stdout.take().unwrap();
 let (tx,rx)=std::sync::mpsc::channel();
 let reader=std::thread::spawn(move||{
  for line in BufReader::new(stdout).lines(){
   if line.unwrap().trim()=="LOCKED_ACK"{let _=tx.send(());break;}
  }
 });
 rx.recv_timeout(Duration::from_secs(30)).expect("child did not acquire and acknowledge");
 assert!(matches!(Db::open(&dir,SyncPolicy::EveryBatch),Err(Error::Busy)));
 child.0.kill().unwrap();assert!(!child.0.wait().unwrap().success());reader.join().unwrap();
 let mut db=Db::open(&dir,SyncPolicy::EveryBatch).unwrap();
 assert_eq!(db.scan_all(b"").unwrap(),vec![(b"ack".to_vec(),b"confirmed".to_vec()),(b"wal".to_vec(),b"confirmed too".to_vec())]);
 db.put(b"after",b"ok").unwrap();db.close().unwrap();drop(db);
 let db=Db::open(&dir,SyncPolicy::EveryBatch).unwrap();
 assert_eq!(db.try_get(b"after").unwrap(),Some(b"ok".to_vec()));drop(db);
 fs::remove_dir_all(&dir).unwrap();
 println!("LSM_LOCK_KILL_RECOVERY_PASS");
}
