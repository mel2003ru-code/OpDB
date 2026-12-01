use opdb_core::lsm::{db::Db,SyncPolicy};
use std::fs;
struct Temp(std::path::PathBuf);
impl Drop for Temp {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
#[test]
fn prefix_limit_skips_irrelevant_blocks_but_not_tombstones(){
 let t=Temp(std::env::temp_dir().join(format!("opdb-review-053-{}",std::process::id())));
 fs::create_dir(&t.0).unwrap();
 let mut db=Db::open(&t.0,SyncPolicy::EveryBatch).unwrap();
 for k in [b"a",b"b",b"c",b"d",b"e",b"f"] {
  db.put(k,&vec![k[0];3000]).unwrap();
 }
 db.flush().unwrap();
 db.delete(b"b").unwrap();db.put(b"c",b"new").unwrap();db.flush().unwrap();
 db.delete(b"c").unwrap();db.put(b"d",b"latest").unwrap();
 assert_eq!(db.scan_limit(b"",2).unwrap(),vec![(b"a".to_vec(),vec![b'a';3000]),(b"d".to_vec(),b"latest".to_vec())]);
 assert_eq!(db.scan_limit(b"c",10).unwrap(),vec![]);
 assert_eq!(db.scan_limit(b"e",1).unwrap(),vec![(b"e".to_vec(),vec![b'e';3000])]);
 db.close().unwrap();drop(db);
 let db=Db::open(&t.0,SyncPolicy::EveryBatch).unwrap();
 assert_eq!(db.scan_limit(b"",4).unwrap(),vec![(b"a".to_vec(),vec![b'a';3000]),(b"d".to_vec(),b"latest".to_vec()),(b"e".to_vec(),vec![b'e';3000]),(b"f".to_vec(),vec![b'f';3000])]);
 let path=t.0.join("sst-00000001.sst");
 let mut bytes=fs::read(&path).unwrap();
 // Each single-entry block is 9 header + 1 key + 3000 payload + 4 CRC.
 bytes[5*3014+20]^=0x40;fs::write(&path,bytes).unwrap();
 assert_eq!(db.scan_limit(b"",2).unwrap(),vec![(b"a".to_vec(),vec![b'a';3000]),(b"d".to_vec(),b"latest".to_vec())]);
 assert!(db.scan_limit(b"f",1).is_err());
 assert!(db.scan_all(b"").is_err());
 println!("L12_INDEPENDENT_LIMIT_TOMBSTONE_CORRUPTION_PASS");
}
