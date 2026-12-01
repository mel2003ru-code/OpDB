//! Bulk workload adapter; timing excludes parsing and verification.
use opdb_core::lsm::{db::Db, sync_policy_name, SyncPolicy};
use opdb_core::Op;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::time::Instant;

pub type Row = (Vec<u8>, Vec<u8>);
pub struct BulkReport {
    pub rows: usize,
    pub distinct_keys: usize,
    pub insert_ms: f64,
    pub close_ms: f64,
    pub verified: bool,
}
fn error(e: impl std::fmt::Debug) -> String { format!("{e:?}") }

fn decode_hex(s: &str) -> Result<Vec<u8>, String> {
    fn digit(b:u8)->Option<u8> {
        match b { b'0'..=b'9'=>Some(b-b'0'), b'a'..=b'f'=>Some(b-b'a'+10),
            b'A'..=b'F'=>Some(b-b'A'+10), _=>None }
    }
    if s.len()%2!=0 { return Err("odd hex length".into()); }
    s.as_bytes().chunks_exact(2).map(|p| {
        let hi=digit(p[0]).ok_or("invalid hex digit")?;
        let lo=digit(p[1]).ok_or("invalid hex digit")?;
        Ok((hi<<4)|lo)
    }).collect::<Result<Vec<_>,&str>>().map_err(str::to_owned)
}

pub fn read_rows(path:&Path)->Result<Vec<Row>,String> {
    let reader=BufReader::new(File::open(path).map_err(error)?);
    let mut rows=Vec::new();
    for (i,line) in reader.lines().enumerate() {
        let line=line.map_err(error)?;
        let (k,v)=line.split_once(' ').ok_or_else(||format!("missing separator on row {}",i+1))?;
        rows.push((decode_hex(k)?,decode_hex(v)?));
    }
    Ok(rows)
}

/// Requires a fresh database directory; the independent model uses last-write-wins.
pub fn run(rows:&[Row],dir:&Path,batch:usize,policy:SyncPolicy)->Result<BulkReport,String> {
    if batch==0 { return Err("batch must be positive".into()); }
    let model: BTreeMap<_,_> = rows.iter().cloned().collect();
    fs::create_dir(dir).map_err(error)?;
    let mut db=Db::open(dir,policy).map_err(error)?;
    db.set_compaction_trigger(Some(4));
    let mut estimated_bytes=0usize;
    let start=Instant::now();
    for chunk in rows.chunks(batch) {
        let ops:Vec<Op>=chunk.iter().map(|(k,v)|Op::Put(k.clone(),v.clone())).collect();
        db.write_batch(&ops).map_err(error)?;
        for (k,v) in chunk {
            estimated_bytes=estimated_bytes.saturating_add(k.len()).saturating_add(v.len()).saturating_add(16);
        }
        // Workload-level bounded memtable; conservative for overwritten keys.
        if estimated_bytes>=4*1024*1024 {
            db.flush().map_err(error)?;
            estimated_bytes=0;
        }
    }
    let insert_ms=start.elapsed().as_secs_f64()*1000.0;
    let start=Instant::now();
    db.close().map_err(error)?;
    drop(db);
    let close_ms=start.elapsed().as_secs_f64()*1000.0;
    let mut db=Db::open(dir,policy).map_err(error)?;
    let mut verified=db.torn_tail().is_none();
    for (k,v) in &model {
        if db.try_get(k).map_err(error)?.as_ref()!=Some(v) { verified=false; }
    }
    let actual=db.scan_all(b"").map_err(error)?;
    verified &= actual.len()==model.len()
        && actual.iter().zip(model.iter()).all(|((ak,av),(k,v))|ak==k && av==v);
    db.close().map_err(error)?;
    Ok(BulkReport{rows:rows.len(),distinct_keys:model.len(),insert_ms,close_ms,verified})
}

fn main()->Result<(),String> {
    let args:Vec<_>=std::env::args_os().collect();
    if args.len()!=5 { return Err("usage: lsm_bulk rows_file dir batch every_batch|on_close|never".into()); }
    let batch=args[3].to_str().ok_or("invalid batch")?.parse::<usize>().map_err(error)?;
    let policy=match args[4].to_str() {
        Some("every_batch")=>SyncPolicy::EveryBatch,
        Some("on_close")=>SyncPolicy::OnClose,
        Some("never")=>SyncPolicy::Never,
        _=>return Err("invalid sync policy".into()),
    };
    let result=read_rows(Path::new(&args[1])).and_then(|rows| run(&rows,Path::new(&args[2]),batch,policy));
    match result {
        Ok(report)=>{
            println!("{{\"engine\":\"opdb-lsm\",\"rows\":{},\"distinct_keys\":{},\"batch\":{},\"sync\":\"{}\",\"insert_ms\":{:.6},\"close_ms\":{:.6},\"verified\":{}}}",
                report.rows,report.distinct_keys,batch,sync_policy_name(policy),report.insert_ms,report.close_ms,report.verified);
            if !report.verified { std::process::exit(1); }
        }
        Err(e)=>{
            println!("{{\"engine\":\"opdb-lsm\",\"verified\":false}}");
            return Err(e);
        }
    }
    Ok(())
}
