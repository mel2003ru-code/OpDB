use opdb_core::lsm::sstable::{write_sstable,SsTable};
use std::fs;

#[test]
fn empty_and_binary_table_every_offset_and_truncation(){
 let dir=std::env::temp_dir().join(format!("opdb-review-059-{}",std::process::id()));
 fs::create_dir(&dir).unwrap();
 let p=dir.join("good");let q=dir.join("bad");
 for model in [vec![],vec![(vec![],Some(vec![])),(vec![0,255],None),(vec![255],Some(vec![0,255,1]))]] {
  write_sstable(&p,&model).unwrap();
  let original=fs::read(&p).unwrap();
  let table=SsTable::open(&p).unwrap();
  assert_eq!(table.iter_all().unwrap(),model);drop(table);
  for i in 0..original.len(){
   let mut b=original.clone();b[i]^=0x5a;fs::write(&q,&b).unwrap();
   if let Ok(t)=SsTable::open(&q){
    for (k,v) in &model {if let Ok(got)=t.get(k){assert_eq!(got,Some(v.clone()),"offset {i}");}}
    assert!(t.iter_all().is_err(),"undetected {i}");
   }
   fs::write(&q,&original[..i]).unwrap();
   assert!(SsTable::open(&q).is_err(),"truncation {i}");
  }
  println!("REVIEW_SST_BYTES={} (flip plus truncation)",original.len());
 }
 fs::remove_dir_all(&dir).unwrap();
}
