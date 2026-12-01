use opdb_core::lsm::{db::Db,wal::{read_wal,repair_wal,WalWriter},SyncPolicy};
use opdb_core::{Error,Op};
use std::fs;
struct Temp(std::path::PathBuf);
impl Drop for Temp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
#[test]
fn independent_header_faults_and_legacy_live_segment_are_nondestructive(){
 let t=Temp(std::env::temp_dir().join(format!("opdb-review-061-{}",std::process::id())));
 fs::create_dir(&t.0).unwrap();
 let p=t.0.join("wal-00000001.log");
 let mut w=WalWriter::create(&p,SyncPolicy::EveryBatch).unwrap();
 let first=vec![Op::Put(vec![255],vec![0,255]),Op::Put(vec![],vec![])];
 let second=vec![Op::Delete(vec![255]),Op::Put(b"second".to_vec(),vec![1,2,3])];
 w.append_batch(&first).unwrap();let at=w.bytes_written() as usize;
 w.append_batch(&second).unwrap();w.close().unwrap();
 let good=fs::read(&p).unwrap();
 // Independently calculated byte offsets for the kind/length/CRC frame.
 for start in [12,at]{
  for i in 0..13{
   let mut bad=good.clone();bad[start+i]^=0xff;fs::write(&p,&bad).unwrap();
   assert!(matches!(read_wal(&p),Err(Error::Corrupt{offset}) if offset==start as u64));
   assert!(repair_wal(&p).is_err());assert!(Db::open(&t.0,SyncPolicy::EveryBatch).is_err());
   assert_eq!(fs::read(&p).unwrap(),bad);
  }
 }
 fs::write(&p,&good).unwrap();
 let old=t.0.join("wal-00000002.log");let orphan=t.0.join("sst-00000009.sst.tmp");
 let legacy=b"OPDBWAL\0\0\0\0\0";
 fs::write(&old,legacy).unwrap();fs::write(&orphan,b"retain until valid open").unwrap();
 assert!(matches!(Db::open(&t.0,SyncPolicy::EveryBatch),Err(Error::UnsupportedVersion(0))));
 assert_eq!(fs::read(&p).unwrap(),good);assert_eq!(fs::read(&old).unwrap(),legacy);
 assert_eq!(fs::read(&orphan).unwrap(),b"retain until valid open");
 fs::remove_file(old).unwrap();
 let db=Db::open(&t.0,SyncPolicy::EveryBatch).unwrap();
 assert_eq!(db.scan_all(b"").unwrap(),vec![(vec![],vec![]),(b"second".to_vec(),vec![1,2,3])]);
 println!("WAL_V1_INDEPENDENT_26_HEADER_FAULTS_PASS");
}
