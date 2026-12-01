use opdb_core::lsm::{db::Db, SyncPolicy};
use opdb_core::Op;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{atomic::{AtomicU64, Ordering}, mpsc};
use std::time::Duration;

static NEXT: AtomicU64 = AtomicU64::new(0);
const CHILD_DIR: &str = "OPDB_L14_CHILD_DIR";
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p=std::env::temp_dir().join(format!("opdb-l14-{}-{}",
            std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)));
        fs::create_dir(&p).unwrap(); Self(p)
    }
}
impl Drop for Temp { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) { let _=self.0.kill(); let _=self.0.wait(); }
}
fn key(prefix:u8,i:u32)->Vec<u8> {
    let mut k=vec![prefix]; k.extend_from_slice(&i.to_be_bytes()); k
}
fn value(i:u32)->Vec<u8> { i.wrapping_mul(1234567).to_le_bytes().to_vec() }

fn child(dir:PathBuf) {
    let mut db=Db::open(dir,SyncPolicy::EveryBatch).unwrap();
    let mut input=std::io::stdin().lock();
    let mut output=std::io::stdout().lock();
    for i in 1..=100u32 {
        db.write_batch(&[
            Op::Put(key(b'k',i),value(i)),
            Op::Put(key(b'm',i),vec![i as u8;17]),
        ]).unwrap();
        if i%4==0 { db.flush().unwrap(); }
        if i%8==0 { db.compact().unwrap(); }
        writeln!(output,"\nACK {i}").unwrap(); output.flush().unwrap();
        // One permit authorizes exactly one more batch. Parent can kill
        // immediately after ACK or while at most one batch is in flight.
        let mut permit=[0]; input.read_exact(&mut permit).unwrap();
        assert_eq!(permit,[1]);
    }
    panic!("child unexpectedly reached end without being killed");
}

#[test]
fn killed_batches_survive() {
    if let Some(dir)=std::env::var_os(CHILD_DIR) {
        child(PathBuf::from(dir)); return;
    }
    let mut state=87391u64;
    let mut targets = std::collections::BTreeSet::new();
    for round in 0..10 {
        state=state.wrapping_mul(6364136223846793005).wrapping_add(1);
        let mut target=9+((state>>32)%19) as u32;
        while !targets.insert(target) { target=9+(target-9+1)%19; }
        let dir=Temp::new();
        let mut process=Process(Command::new(std::env::current_exe().unwrap())
            .args(["--exact","killed_batches_survive","--nocapture","--test-threads=1"])
            .env(CHILD_DIR,&dir.0).stdin(Stdio::piped()).stdout(Stdio::piped())
            .stderr(Stdio::inherit()).spawn().expect("L14 child spawn failed"));
        let stdout=process.0.stdout.take().unwrap();
        let mut stdin=process.0.stdin.take().unwrap();
        let (tx,rx)=mpsc::channel();
        let reader=std::thread::spawn(move|| {
            for line in BufReader::new(stdout).lines() {
                let Ok(line)=line else { break; };
                if let Some(ack)=line.strip_prefix("ACK ") {
                    if tx.send(ack.parse::<u32>().expect("malformed ACK")).is_err() { break; }
                }
            }
        });
        for i in 1..=target {
            assert_eq!(rx.recv_timeout(Duration::from_secs(30)).expect("child ACK missing"),i,
                "round {round}");
            if i<target { stdin.write_all(&[1]).unwrap(); stdin.flush().unwrap(); }
        }
        let allow_extra=round%2==1;
        if allow_extra { stdin.write_all(&[1]).unwrap(); stdin.flush().unwrap(); }
        process.0.kill().expect("kill failed");
        assert!(!process.0.wait().unwrap().success(),"child exited normally");
        drop(stdin); reader.join().unwrap();
        let mut db=Db::open(&dir.0,SyncPolicy::EveryBatch).unwrap();
        let max=target+if allow_extra {1}else{0};
        for i in 1..=100 {
            let a=db.try_get(&key(b'k',i)).unwrap();
            let b=db.try_get(&key(b'm',i)).unwrap();
            if i<=target {
                assert_eq!(a,Some(value(i)),"round {round} batch {i}");
                assert_eq!(b,Some(vec![i as u8;17]));
            } else if i<=max {
                assert_eq!(a.is_some(),b.is_some(),"partially committed batch");
                if a.is_some() {
                    assert_eq!(a,Some(value(i))); assert_eq!(b,Some(vec![i as u8;17]));
                }
            } else { assert_eq!(a,None); assert_eq!(b,None); }
        }
        let expected=db.scan_all(b"").unwrap();
        assert!(expected.len()>=2*target as usize && expected.len()<=2*max as usize);
        if db.torn_tail().is_some() { db.repair().unwrap(); }
        db.put(b"after",b"recovery").unwrap();
        db.close().unwrap(); drop(db);
        let db=Db::open(&dir.0,SyncPolicy::EveryBatch).unwrap();
        assert_eq!(db.try_get(b"after").unwrap(),Some(b"recovery".to_vec()));
        let mut expected = expected;
        expected.push((b"after".to_vec(), b"recovery".to_vec()));
        expected.sort_by(|a,b| a.0.cmp(&b.0));
        assert_eq!(db.scan_all(b"").unwrap(), expected);
        println!("L14_KILL_PASS round={round} ack={target} allow_extra={allow_extra}");
    }
    assert_eq!(targets.len(),10);
}
