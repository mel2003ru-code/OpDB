#![cfg(unix)]
use opdb_core::btree_disk::{CachePolicy, DiskPage, PageStore, PageStoreError, encode};
use std::{collections::BTreeMap, fs::{self, OpenOptions, FileTimes}, io::{Seek, SeekFrom, Write},
    path::PathBuf, process::Command, sync::atomic::{AtomicU64, Ordering}, time::{Duration, Instant, UNIX_EPOCH}};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let p=std::env::temp_dir().join(format!("opdb090-{}-{}",std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)));
        fs::create_dir(&p).unwrap(); Self(p)
    }
    fn file(&self)->PathBuf {self.0.join("pages")}
}
impl Drop for Fixture {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
fn seed(n:usize, seed:u64)->(Fixture,PageStore,BTreeMap<u64,DiskPage>) {
    let f=Fixture::new();let mut store=PageStore::create(f.file()).unwrap();let mut model=BTreeMap::new();
    let mut state=seed;
    for i in 0..n {
        state=state.wrapping_mul(6364136223846793005).wrapping_add(1);
        let id=store.allocate_page_id().unwrap();
        let p=DiskPage{id,generation:1,entries:vec![(vec![],vec![]),(vec![0,i as u8],state.to_le_bytes().to_vec())],children:vec![]};
        store.append_page(&p).unwrap();model.insert(id,p);
    }
    store.sync().unwrap();(f,store,model)
}
fn oracle(policy:&str,capacity:usize,trace:&[u64])->(u64,u64,u64) {
    let code="import sys; p=sys.argv[1]; c=int(sys.argv[2]); q=[]; h=m=e=0\nfor x in map(int,sys.argv[3].split(',')):\n if x in q:\n  h+=1\n  if p=='lru': q.remove(x); q.append(x)\n else:\n  m+=1\n  if c:\n   if len(q)==c: q.pop(0); e+=1\n   q.append(x)\nprint(h,m,e)";
    let result=Command::new("python3").args(["-c",code,policy,&capacity.to_string(),&trace.iter().map(u64::to_string).collect::<Vec<_>>().join(",")]).output().unwrap();
    assert!(result.status.success());let v:Vec<u64>=String::from_utf8(result.stdout).unwrap().split_whitespace().map(|x|x.parse().unwrap()).collect();
    (v[0],v[1],v[2])
}

#[test]
fn actual_page_reads_match_python_fifo_lru_and_remain_bounded() {
    let trace=[1,2,1,3,1,2,1,4,1,2,3,1,1,4];
    let mut outcomes=Vec::new();
    for (policy,label) in [(CachePolicy::Fifo,"fifo"),(CachePolicy::Lru,"lru")] {
        let (_f,mut db,model)=seed(4,90031);
        let budget=2*db.cache_stats().slot_bytes;
        db.configure_cache(policy,budget).unwrap();
        for id in trace {assert_eq!(db.read_page(id).unwrap(),model[&id]);assert!(db.cache_stats().allocated_bytes<=budget);}
        let s=db.cache_stats();let expected=oracle(label,s.capacity_pages,&trace);
        assert_eq!((s.hits,s.misses,s.evictions),expected);
        assert_eq!(s.page_file_reads,s.misses);assert!(s.page_file_reads<trace.len() as u64);
        assert_eq!(s.capacity_pages,2);outcomes.push(s.hits);
    }
    assert_ne!(outcomes[0],outcomes[1]);
}

#[test]
fn configuration_never_changes_pages_ids_or_prior_state_on_failure() {
    let (f,mut db,model)=seed(5,90117);let original=fs::read(f.file()).unwrap();
    let slot=db.cache_stats().slot_bytes;
    for policy in [CachePolicy::Fifo,CachePolicy::Lru] {
        for budget in [0,slot-1,slot,2*slot,3*slot+7] {
            db.configure_cache(policy,budget).unwrap();let s=db.cache_stats();
            assert_eq!(s.budget_bytes,budget);assert_eq!((s.hits,s.misses,s.evictions,s.page_file_reads),(0,0,0,0));
            assert!(s.allocated_bytes<=budget);assert!(s.capacity_pages<=budget/slot);
            for id in [5,1,3,5,1] {assert_eq!(db.read_page(id).unwrap(),model[&id]);}
            let before=db.cache_stats();assert!(db.configure_cache(policy,64*1024*1024+1).is_err());
            assert_eq!(db.cache_stats(),before);assert_eq!(fs::read(f.file()).unwrap(),original);
        }
    }
    assert_eq!(db.allocate_page_id().unwrap(),6);
    let before=db.cache_stats();assert!(matches!(db.read_page(999),Err(PageStoreError::UnknownPageId(999))));assert_eq!(db.cache_stats(),before);
    drop(db);let mut reopened=PageStore::open(f.file()).unwrap();
    for (id,page) in model {assert_eq!(reopened.read_page(id).unwrap(),page);}
}

#[test]
fn append_invalidates_and_external_writes_are_not_served_stale() {
    let (f,mut db,model)=seed(3,90193);let budget=3*db.cache_stats().slot_bytes;
    db.configure_cache(CachePolicy::Lru,budget).unwrap();db.read_page(1).unwrap();db.read_page(1).unwrap();
    let id=db.allocate_page_id().unwrap();let page=DiskPage{id,generation:2,entries:vec![(b"new".to_vec(),vec![99])],children:vec![]};
    db.append_page(&page).unwrap();assert_eq!(db.cache_stats().cached_pages,0);
    assert_eq!(db.read_page(id).unwrap(),page);assert_eq!(db.read_page(1).unwrap(),model[&1]);
    let mut changed=model[&1].clone();changed.entries[1].1=vec![77,88];
    let mut raw=OpenOptions::new().write(true).open(f.file()).unwrap();
    raw.seek(SeekFrom::Start(0)).unwrap();raw.write_all(&encode(&changed).unwrap()).unwrap();
    raw.set_times(FileTimes::new().set_modified(UNIX_EPOCH+Duration::from_secs(17))).unwrap();raw.sync_all().unwrap();
    assert_eq!(db.read_page(1).unwrap(),changed);
    raw.seek(SeekFrom::Start(2000)).unwrap();raw.write_all(&[0xAA]).unwrap();
    raw.set_times(FileTimes::new().set_modified(UNIX_EPOCH+Duration::from_secs(19))).unwrap();raw.sync_all().unwrap();
    assert!(db.read_page(1).is_err());
}

#[test]
fn truncated_file_and_failed_writer_cannot_be_revived_by_configuration() {
    let (f,mut db,_)=seed(3,90241);let budget=2*db.cache_stats().slot_bytes;
    db.configure_cache(CachePolicy::Fifo,budget).unwrap();db.read_page(1).unwrap();
    let raw=OpenOptions::new().write(true).open(f.file()).unwrap();raw.set_len(1).unwrap();raw.sync_all().unwrap();
    assert!(db.read_page(1).is_err());
    let id=db.allocate_page_id().unwrap();let page=DiskPage{id,generation:1,entries:vec![],children:vec![]};
    assert!(matches!(db.append_page(&page),Err(PageStoreError::UnexpectedFileLength{..})));
    assert!(matches!(db.configure_cache(CachePolicy::Fifo,0),Err(PageStoreError::Failed)));
    assert!(matches!(db.read_page(1),Err(PageStoreError::Failed)));
}

#[test]
fn seeded_real_page_traces_and_paired_measurements() {
    let (f,db,model)=seed(8,90077);let slot=db.cache_stats().slot_bytes;drop(db);
    let trace:Vec<u64>=(0..1000).map(|i|[1,2,1,3,1,2,1,4,1,5][i%10]).collect();
    let expected=[oracle("fifo",0,&trace),oracle("fifo",3,&trace),oracle("lru",3,&trace)];
    let mut raw=Vec::new();
    for pair in 0..15 {
        let order=if pair%2==0 {[0,1,2]} else {[2,1,0]};
        for mode in order {
            let mut store=PageStore::open(f.file()).unwrap();let policy=if mode==2 {CachePolicy::Lru}else{CachePolicy::Fifo};
            let budget=if mode==0 {0}else{3*slot};store.configure_cache(policy,budget).unwrap();
            let begin=Instant::now();for id in &trace {assert_eq!(store.read_page(*id).unwrap(),model[id]);}
            let ns=begin.elapsed().as_nanos();let s=store.cache_stats();
            assert_eq!((s.hits,s.misses,s.evictions),expected[mode]);assert_eq!(s.page_file_reads,s.misses);assert!(s.allocated_bytes<=budget);
            raw.push(format!("{{\"pair\":{pair},\"mode\":{mode},\"elapsed_ns\":{ns},\"hits\":{},\"misses\":{},\"evictions\":{},\"page_file_reads\":{},\"allocated_bytes\":{},\"budget_bytes\":{budget}}}",s.hits,s.misses,s.evictions,s.page_file_reads,s.allocated_bytes));
        }
    }
    println!("TASK_090_JSON={{\"seed\":90077,\"pairs\":15,\"queries_per_sample\":1000,\"page_bytes\":4096,\"profile\":\"cargo test debug\",\"note\":\"setup excluded; answers checked inside timing; file operations are not device I/O; source SHA supplied by checkout/controller\",\"samples\":[{}]}}",raw.join(","));
}
