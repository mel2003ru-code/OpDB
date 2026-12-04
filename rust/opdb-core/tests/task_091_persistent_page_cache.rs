#![cfg(unix)]
use opdb_core::btree_disk::{self, CachePolicy, DiskPage};
use opdb_core::btree_manifest::{decode_manifest, CommitBoundary, ManifestError, RootPublisher};
use opdb_core::btree_persistent::{Mutation, PersistentBTree, PersistentError};
use std::{collections::BTreeMap, fs, io::{self,Read,Seek,SeekFrom,Write}, path::PathBuf, time::{Instant,SystemTime,UNIX_EPOCH}};
struct Temp(PathBuf);
impl Temp {
    fn new(seed:u64)->Self {
        let p=std::env::temp_dir().join(format!("task091-{}-{}-{seed}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&p).unwrap();Self(p)
    }
    fn paths(&self)->(PathBuf,PathBuf){(self.0.join("pages"),self.0.join("manifest"))}
}
impl Drop for Temp {fn drop(&mut self){fs::remove_dir_all(&self.0).unwrap();}}
type Model=BTreeMap<Vec<u8>,Vec<u8>>;
fn build(seed:u64)->(Temp,Model){
    let d=Temp::new(seed);let(p,m)=d.paths();let mut oracle=Model::new();let mut state=seed;
    oracle.insert(vec![],vec![0,255]);oracle.insert(vec![255],vec![]);
    for i in 0..160_u32 {
        state^=state<<13;state^=state>>7;state^=state<<17;
        let mut k=vec![(state>>32)as u8];k.extend_from_slice(&i.to_be_bytes());
        oracle.insert(k,vec![state as u8;72+(i%11)as usize]);
    }
    let mut t=PersistentBTree::create(&p,&m).unwrap();
    t.batch(&oracle.iter().map(|(k,v)|Mutation::Put(k.clone(),v.clone())).collect::<Vec<_>>()).unwrap();
    assert!(fs::metadata(&p).unwrap().len()>3*4096);drop(t);(d,oracle)
}
fn rows(model:&Model)->Vec<(Vec<u8>,Vec<u8>)>{model.iter().map(|(k,v)|(k.clone(),v.clone())).collect()}
fn trace(t:&mut PersistentBTree,model:&Model){
    let keys:Vec<_>=model.keys().collect();
    for i in 0..64 {
        if i%4==0 {
            let a=(i*3)%keys.len();let b=(i*7+3)%keys.len();let(lo,hi)=(keys[a.min(b)],keys[a.max(b)]);
            let expected:Vec<_>=model.iter().filter(|(k,_)|k.as_slice()>=lo.as_slice()&&k.as_slice()<=hi.as_slice()).map(|(k,v)|(k.clone(),v.clone())).collect();
            assert_eq!(t.range(Some(lo),Some(hi)).unwrap(),expected);
        }else{
            let k=keys[(i*37)%keys.len()];assert_eq!(t.get(k).unwrap().as_ref(),model.get(k));
        }
    }
}
#[test]
fn real_split_queries_mutation_reopen_and_disabled_defaults(){
    for seed in [91037,91083] {
        let(d,mut model)=build(seed);let(p,m)=d.paths();
        for mode in 0..3 {
            let mut t=PersistentBTree::open(&p,&m).unwrap();assert_eq!(t.page_cache_stats().budget_bytes,0);
            let budget=if mode==0{0}else{32*t.page_cache_stats().slot_bytes};
            t.configure_page_cache(if mode==1{CachePolicy::Fifo}else{CachePolicy::Lru},budget).unwrap();trace(&mut t,&model);
            assert_eq!(t.entries().unwrap(),rows(&model));assert_eq!(t.get(b"absent-long-key").unwrap(),None);
            assert!(t.range(Some(b"z"),Some(b"a")).unwrap().is_empty());
            let stats=t.page_cache_stats();assert!(stats.allocated_bytes<=budget);if mode!=0{assert!(stats.hits>0)}
            let k=model.keys().nth(7).unwrap().clone();let v=vec![mode as u8,seed as u8,0,255];
            t.put(k.clone(),v.clone()).unwrap();model.insert(k,v);
            t.delete(&[]).unwrap();model.remove(&Vec::<u8>::new());
            t.put(vec![0,0,255,mode as u8],vec![]).unwrap();model.insert(vec![0,0,255,mode as u8],vec![]);
            assert_eq!(t.entries().unwrap(),rows(&model));drop(t);
            let mut reopened=PersistentBTree::open(&p,&m).unwrap();assert_eq!(reopened.page_cache_stats().allocated_bytes,0);assert_eq!(reopened.entries().unwrap(),rows(&model));
        }
    }
}
#[test]
fn budget_boundaries_rejected_configuration_and_oversized_record_are_atomic(){
    let(d,model)=build(91109);let(p,m)=d.paths();let mut t=PersistentBTree::open(&p,&m).unwrap();let slot=t.page_cache_stats().slot_bytes;
    for budget in [0,slot-1,slot,slot*3] {
        t.configure_page_cache(CachePolicy::Lru,budget).unwrap();trace(&mut t,&model);assert!(t.page_cache_stats().allocated_bytes<=budget);
        if budget<slot {assert_eq!(t.page_cache_stats().hits,0);assert_eq!(t.page_cache_stats().capacity_pages,0)}
    }
    let before=t.page_cache_stats();let generation=t.generation();let page_bytes=fs::read(&p).unwrap();let manifest_bytes=fs::read(&m).unwrap();
    for budget in [64*1024*1024+1,usize::MAX] {
        assert!(t.configure_page_cache(CachePolicy::Fifo,budget).is_err());assert_eq!(t.page_cache_stats(),before);
    }
    assert!(matches!(t.put(b"oversized".to_vec(),vec![9;5000]),Err(PersistentError::RecordTooLarge)));
    assert_eq!(fs::read(&p).unwrap(),page_bytes);assert_eq!(fs::read(&m).unwrap(),manifest_bytes);assert_eq!(t.generation(),generation);
    assert_eq!(t.entries().unwrap(),rows(&model));
}
#[test]
fn warmed_real_cache_detects_corruption_and_truncation_and_stays_poisoned(){
    for truncate in [false,true] {
        let(d,model)=build(91127+u64::from(truncate));let(p,m)=d.paths();let mut t=PersistentBTree::open(&p,&m).unwrap();
        t.configure_page_cache(CachePolicy::Lru,32*t.page_cache_stats().slot_bytes).unwrap();trace(&mut t,&model);assert!(t.page_cache_stats().hits>0);
        let mut f=fs::OpenOptions::new().read(true).write(true).open(&p).unwrap();
        if truncate {f.set_len(0).unwrap()}else{
            let root=decode_manifest(&fs::read(&m).unwrap()).unwrap().root_id;
            let bytes=fs::read(&p).unwrap();let index=bytes.chunks_exact(4096).position(|raw|btree_disk::decode(raw).unwrap().id==root).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(25));f.seek(SeekFrom::Start(index as u64*4096+4095)).unwrap();let mut b=[0];f.read_exact(&mut b).unwrap();
            f.seek(SeekFrom::Start(index as u64*4096+4095)).unwrap();f.write_all(&[b[0]^0x80]).unwrap();
        }
        f.sync_all().unwrap();assert!(t.range(None,None).is_err());assert!(matches!(t.configure_page_cache(CachePolicy::Fifo,0),Err(PersistentError::Poisoned)));
        drop(t);assert!(PersistentBTree::open(&p,&m).is_err());
    }
}
#[test]
fn publication_faults_cannot_be_cleared_by_cache_configuration(){
    let(d,model)=build(91153);let(p,m)=d.paths();let mut t=PersistentBTree::open(&p,&m).unwrap();t.configure_page_cache(CachePolicy::Fifo,131328).unwrap();trace(&mut t,&model);
    let key=model.keys().nth(9).unwrap().clone();
    assert!(t.batch_with_hook(&[Mutation::Put(key,vec![1,2,3])],|b|if b==CommitBoundary::DataSynced{Err(io::Error::other("injected before manifest"))}else{Ok(())}).is_err());
    assert!(matches!(t.configure_page_cache(CachePolicy::Lru,131328),Err(PersistentError::Poisoned)));drop(t);
    let mut reopened=PersistentBTree::open(&p,&m).unwrap();assert_eq!(reopened.entries().unwrap(),rows(&model));drop(reopened);
    let d=Temp::new(91159);let(p,m)=d.paths();let mut publisher=RootPublisher::create(&p,&m).unwrap();let id=publisher.allocate_page_id().unwrap();
    let leaf=DiskPage{id,generation:1,entries:vec![],children:vec![]};
    assert!(publisher.publish_with_hook(&[leaf],id,|b|if b==CommitBoundary::DataSynced{Err(io::Error::other("publisher fault"))}else{Ok(())}).is_err());
    assert!(matches!(publisher.configure_page_cache(CachePolicy::Fifo,8192),Err(ManifestError::Failed)));
}
#[test]
fn paired_measurement_of_verified_real_point_and_range_queries(){
    let(d,model)=build(91097);let(p,m)=d.paths();let mut raw=Vec::new();
    for pair in 0..15 {
        for mode in if pair%2==0{[0,1,2]}else{[2,1,0]} {
            let mut t=PersistentBTree::open(&p,&m).unwrap();let budget=if mode==0{0}else{32*t.page_cache_stats().slot_bytes};
            t.configure_page_cache(if mode==1{CachePolicy::Fifo}else{CachePolicy::Lru},budget).unwrap();
            let begin=Instant::now();trace(&mut t,&model);let elapsed=begin.elapsed().as_nanos();let s=t.page_cache_stats();assert!(s.allocated_bytes<=budget);
            raw.push(format!("{{\"pair\":{pair},\"mode\":{mode},\"elapsed_ns\":{elapsed},\"hits\":{},\"misses\":{},\"evictions\":{},\"page_file_reads\":{},\"allocated_bytes\":{},\"budget_bytes\":{budget}}}",s.hits,s.misses,s.evictions,s.page_file_reads,s.allocated_bytes));
        }
    }
    println!("TASK_091_JSON={{\"seed\":91097,\"pairs\":15,\"queries_per_sample\":64,\"profile\":\"cargo test debug\",\"note\":\"fresh handles/cache states; one process and immutable file; setup excluded; all answers checked inside timing; OS cache uncontrolled; file operations are not device I/O\",\"samples\":[{}]}}",raw.join(","));
}
