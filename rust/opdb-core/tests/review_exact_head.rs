use opdb_core::lsm::{db::Db,SyncPolicy};
use opdb_core::{Op,Error};
use std::{fs,path::PathBuf,process::{Child,Command,Stdio},io::{BufRead,BufReader,Write},time::Duration};
struct Guard(Child);
impl Drop for Guard{fn drop(&mut self){let _=self.0.kill();let _=self.0.wait();}}
struct Temp(PathBuf);
impl Drop for Temp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
#[test]
fn kill_after_acknowledged_delete_and_overwrite(){
 if let Some(dir)=std::env::var_os("OPDB_REVIEW_L14"){
  let mut db=Db::open(PathBuf::from(dir),SyncPolicy::EveryBatch).unwrap();
  db.write_batch(&[Op::Put(vec![],b"old".to_vec()),Op::Put(vec![255],b"gone".to_vec())]).unwrap();
  db.flush().unwrap();
  db.write_batch(&[Op::Delete(vec![255]),Op::Put(vec![],b"new".to_vec()),Op::Put(vec![0,255],vec![])]).unwrap();
  db.flush().unwrap();
  db.compact().unwrap();
  db.write_batch(&[Op::Put(b"wal".to_vec(),b"ack".to_vec())]).unwrap();
  println!("\nACK_FINAL");std::io::stdout().flush().unwrap();
  loop {std::thread::park();}
 }
 let t=Temp(std::env::temp_dir().join(format!("opdb-review-l14-{}",std::process::id())));
 fs::create_dir(&t.0).unwrap();
 let mut child=Guard(Command::new(std::env::current_exe().unwrap())
  .args(["--exact","kill_after_acknowledged_delete_and_overwrite","--nocapture"])
  .env("OPDB_REVIEW_L14",&t.0).stdout(Stdio::piped()).spawn().unwrap());
 let stdout=child.0.stdout.take().unwrap();
 let (tx,rx)=std::sync::mpsc::channel();
 let reader=std::thread::spawn(move||{
  for line in BufReader::new(stdout).lines(){
   if line.unwrap().trim()=="ACK_FINAL"{let _=tx.send(());break;}
  }
 });
 rx.recv_timeout(Duration::from_secs(30)).expect("child ACK missing");
 assert!(matches!(Db::open(&t.0,SyncPolicy::EveryBatch),Err(Error::Busy)));
 child.0.kill().unwrap();let status=child.0.wait().unwrap();
 #[cfg(unix)] {use std::os::unix::process::ExitStatusExt;assert_eq!(status.signal(),Some(9));}
 assert!(!status.success());reader.join().unwrap();
 let expected=vec![(vec![],b"new".to_vec()),(vec![0,255],vec![]),(b"wal".to_vec(),b"ack".to_vec())];
 let mut db=Db::open(&t.0,SyncPolicy::EveryBatch).unwrap();
 assert_eq!(db.scan_all(b"").unwrap(),expected);
 assert_eq!(db.try_get(&[255]).unwrap(),None);assert!(db.torn_tail().is_none());
 db.put(b"after",b"ok").unwrap();db.flush().unwrap();db.close().unwrap();drop(db);
 let db=Db::open(&t.0,SyncPolicy::EveryBatch).unwrap();
 assert_eq!(db.scan_all(b"").unwrap(),vec![(vec![],b"new".to_vec()),(vec![0,255],vec![]),(b"after".to_vec(),b"ok".to_vec()),(b"wal".to_vec(),b"ack".to_vec())]);
 println!("L14_INDEPENDENT_KILL_DELETE_REOPEN_PASS");
}
