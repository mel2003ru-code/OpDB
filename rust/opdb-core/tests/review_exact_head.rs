use opdb_core::lsm::{db::Db,SyncPolicy};
use std::{fs,path::{Path,PathBuf},process::Command};
struct Temp(PathBuf);
impl Drop for Temp {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}

#[test]
fn paired_sqlite_lsm_smoke_and_independent_cli_oracle() {
    let dir=Temp(std::env::temp_dir().join(format!("opdb-review-l15-{}",std::process::id())));
    fs::create_dir(&dir.0).unwrap();
    let root=Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let report=dir.0.join("comparison.json");
    let target=dir.0.join("release-target");
    let output=Command::new("python").current_dir(&root)
        .env("CARGO_TARGET_DIR",&target)
        .args(["-m","experiments.bench.lsm_compare","--sizes","2000","--value-bytes","16","--runs","2","--batch","1000","--output"])
        .arg(&report).output().expect("comparison failed to launch");
    assert!(output.status.success(),"comparison failed: {} {}",String::from_utf8_lossy(&output.stdout),String::from_utf8_lossy(&output.stderr));
    let checker=String::from(r#"
import json,sys,subprocess
from experiments.bench.data import make_rows,digest
p=json.load(open(sys.argv[1]))
assert p['complete'] is True and p['protocol_run_count_met'] is False
assert p['commit']==subprocess.check_output(['git','rev-parse','HEAD'],text=True).strip()
assert len(p['cells'])==1
c=p['cells'][0]
assert (c['rows'],c['value_bytes'],c['batch'])==(2000,16,1000)
assert c['digest']==digest(make_rows(2000,1,16))
for name,sync in [('sqlite','FULL'),('opdb-lsm','every_batch')]:
    rows=c['samples'][name]
    assert len(rows)==2
    assert all(r['verified'] is True and r['rows']==2000 and r['batch']==1000 and r['sync']==sync for r in rows)
    assert rows[0]['order']!=rows[1]['order']
print('L15_PAIRED_SMOKE_PASS')
print('L15_RAW_JSON='+json.dumps(p,separators=(',',':')))
"#);
    let verified=Command::new("python").current_dir(&root).arg("-c").arg(checker)
        .arg(&report).output().expect("report validation failed to launch");
    assert!(verified.status.success(),"report validation: {}",String::from_utf8_lossy(&verified.stderr));
    print!("{}",String::from_utf8_lossy(&verified.stdout));

    // Independently validate the CLI against fixed binary keys and values.
    let rows=dir.0.join("literal.hex");
    fs::write(&rows,b"ff 00\n 0102\nff ff00\n00 \n").unwrap();
    let dbpath=dir.0.join("literal-db");
    let binary=target.join("release/examples").join(if cfg!(windows){"lsm_bulk.exe"}else{"lsm_bulk"});
    let out=Command::new(&binary).arg(&rows).arg(&dbpath).args(["2","every_batch"]).output().unwrap();
    assert!(out.status.success(),"CLI failed: {:?}",out);
    let db=Db::open(&dbpath,SyncPolicy::EveryBatch).unwrap();
    assert_eq!(db.scan_all(b"").unwrap(),vec![(vec![],vec![1,2]),(vec![0],vec![]),(vec![255],vec![255,0])]);
    drop(db);
    let bad=dir.0.join("bad.hex");fs::write(&bad,b"zz 00\n").unwrap();
    let out=Command::new(&binary).arg(&bad).arg(dir.0.join("bad-db")).args(["2","every_batch"]).output().unwrap();
    assert_eq!(out.status.code(),Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("\"verified\":false"));
    println!("L15_INDEPENDENT_CLI_ORACLE_PASS");
}
