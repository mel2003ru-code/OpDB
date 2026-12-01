use opdb_core::lsm::{db::Db,wal::{read_wal,repair_wal,WalWriter},SyncPolicy};
use opdb_core::{Error,Op};
use std::{fs,path::PathBuf,sync::atomic::{AtomicU64,Ordering}};
static N:AtomicU64=AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
 fn new()->Self{
  let p=std::env::temp_dir().join(format!("opdb-wal-v1-{}-{}",std::process::id(),N.fetch_add(1,Ordering::Relaxed)));
  fs::create_dir(&p).unwrap();Self(p)
 }
}
impl Drop for Temp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
fn fixture(p:&std::path::Path)->(Vec<u8>,Vec<Vec<Op>>,Vec<usize>){
 let batches=vec![vec![Op::Put(vec![],vec![255,0])],vec![Op::Delete(vec![255]),Op::Put(b"second".to_vec(),vec![7;32])],vec![]];
 let mut w=WalWriter::create(p,SyncPolicy::EveryBatch).unwrap();
 let mut ends=vec![w.bytes_written() as usize];
 for b in &batches{w.append_batch(b).unwrap();ends.push(w.bytes_written() as usize);}
 w.close().unwrap();(fs::read(p).unwrap(),batches,ends)
}
#[test]
fn every_single_bit_of_complete_log_is_rejected_without_repair(){
 let t=Temp::new();let p=t.0.join("original");let q=t.0.join("copy");
 let (good,batches,ends)=fixture(&p);
 assert_eq!(&good[8..12],&1u32.to_le_bytes());
 assert_eq!(read_wal(&p).unwrap().batches,batches);
 let mut checked=0;
 for i in 0..good.len(){
  for bit in 0..8{
   let mut bad=good.clone();bad[i]^=1<<bit;
   fs::write(&q,&bad).unwrap();
   let err=read_wal(&q).unwrap_err();
   if i>=12{
    let start=*ends.iter().take(ends.len()-1).filter(|&&e|e<=i).last().unwrap() as u64;
    assert!(matches!(err,Error::Corrupt{offset} if offset==start),"offset {i} bit {bit}: {err:?}");
   }else{assert!(matches!(err,Error::BadMagic|Error::UnsupportedVersion(_)));}
   assert!(repair_wal(&q).is_err());
   assert!(WalWriter::open_append(&q,SyncPolicy::EveryBatch).is_err());
   assert_eq!(fs::read(&q).unwrap(),bad);checked+=1;
  }
 }
 assert_eq!(checked,good.len()*8);
 println!("WAL_V1_BITS_CHECKED={checked}");
}
#[test]
fn each_cut_of_each_record_retains_exact_prior_batches(){
 let t=Temp::new();let (good,batches,ends)=fixture(&t.0.join("original"));let p=t.0.join("copy");
 for i in 0..batches.len(){
  for cut in ends[i]+1..ends[i+1]{
   fs::write(&p,&good[..cut]).unwrap();
   let r=read_wal(&p).unwrap();
   assert_eq!(r.batches,batches[..i]);assert_eq!(r.torn_tail,Some(ends[i] as u64));
   repair_wal(&p).unwrap();
   assert_eq!(fs::read(&p).unwrap(),good[..ends[i]]);
   let mut w=WalWriter::open_append(&p,SyncPolicy::EveryBatch).unwrap();
   w.append_batch(&batches[i]).unwrap();w.close().unwrap();
   assert_eq!(fs::read(&p).unwrap(),good[..ends[i+1]]);
  }
 }
}
#[test]
fn legacy_v0_is_refused_and_directory_preserved(){
 let t=Temp::new();let p=t.0.join("wal-00000001.log");
 // Literal valid v0 empty log; add a complete legacy record using independent IEEE CRC.
 let mut legacy=b"OPDBWAL\0\0\0\0\0".to_vec();
 let mut record=vec![3,0,0,0,0,0,0,0,0];
 let mut crc=!0u32;
 for &b in &record{crc^=b as u32;for _ in 0..8{crc=if crc&1!=0{(crc>>1)^0xedb88320}else{crc>>1};}}
 record.extend_from_slice(&(!crc).to_le_bytes());legacy.extend_from_slice(&record);
 fs::write(&p,&legacy).unwrap();let orphan=t.0.join("sst-00000002.sst.tmp");fs::write(&orphan,b"preserve").unwrap();
 assert!(matches!(read_wal(&p),Err(Error::UnsupportedVersion(0))));
 assert!(matches!(repair_wal(&p),Err(Error::UnsupportedVersion(0))));
 assert!(matches!(WalWriter::open_append(&p,SyncPolicy::EveryBatch),Err(Error::UnsupportedVersion(0))));
 assert!(matches!(Db::open(&t.0,SyncPolicy::EveryBatch),Err(Error::UnsupportedVersion(0))));
 assert_eq!(fs::read(&p).unwrap(),legacy);assert_eq!(fs::read(&orphan).unwrap(),b"preserve");
}
#[test]
fn corrupt_length_in_first_acknowledged_record_never_truncates_second(){
 let t=Temp::new();let mut db=Db::open(&t.0,SyncPolicy::EveryBatch).unwrap();
 db.put(b"first",b"ack").unwrap();db.put(b"second",b"ack").unwrap();db.close().unwrap();drop(db);
 let p=t.0.join("wal-00000001.log");let good=fs::read(&p).unwrap();let mut bad=good.clone();
 bad[12+8]^=0x80;fs::write(&p,&bad).unwrap();
 assert!(matches!(Db::open(&t.0,SyncPolicy::EveryBatch),Err(Error::Corrupt{offset:12})));
 assert!(matches!(repair_wal(&p),Err(Error::Corrupt{offset:12})));
 assert_eq!(fs::read(&p).unwrap(),bad);
 fs::write(&p,&good).unwrap();let db=Db::open(&t.0,SyncPolicy::EveryBatch).unwrap();
 assert_eq!(db.scan_all(b"").unwrap(),vec![(b"first".to_vec(),b"ack".to_vec()),(b"second".to_vec(),b"ack".to_vec())]);
}
