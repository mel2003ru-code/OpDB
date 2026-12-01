//! Test-only process: ACK one EveryBatch-fsynced write, repeat; SIGKILL externally.
use opdb_core::lsm::{db::Db, SyncPolicy};
use std::io::{self, Write};
use std::thread;
use std::time::Duration;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 2 {
        return Err("usage: alpha_kill_worker DIR COUNT".into());
    }
    let count: u32 = args[1].parse().map_err(|_| "invalid count")?;
    if !(32..=16384).contains(&count) {
        return Err("count must be 32..16384".into());
    }
    let mut db = Db::open(&args[0], SyncPolicy::EveryBatch)
        .map_err(|e| format!("open failed: {e:?}"))?;
    let mut stdout = io::stdout().lock();
    for i in 0..count {
        let key = i.to_be_bytes();
        let value = (i ^ 0xA5A5A5A5).to_be_bytes();
        db.put(&key, &value).map_err(|e| format!("put failed: {e:?}"))?;
        writeln!(stdout, "ACK {i}").map_err(|e| e.to_string())?;
        stdout.flush().map_err(|e| e.to_string())?;
        thread::sleep(Duration::from_millis(6));
    }
    db.close().map_err(|e| format!("close failed: {e:?}"))?;
    Ok(())
}
