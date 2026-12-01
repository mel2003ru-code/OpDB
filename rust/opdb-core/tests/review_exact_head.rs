use std::{fs,path::{Path,PathBuf},process::Command};
struct Temp(PathBuf);
impl Drop for Temp {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
#[test]
fn full_paired_bulk_matrix() {
    let dir=Temp(std::env::temp_dir().join(format!("opdb-full-lsm-{}",std::process::id())));
    fs::create_dir(&dir.0).unwrap();
    let root=Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let report=dir.0.join("comparison.json");
    let target=dir.0.join("release-target");
    let out=Command::new("python").current_dir(&root)
        .env("CARGO_TARGET_DIR",&target)
        .args(["-m","experiments.bench.lsm_compare","--sizes","10000,100000","--value-bytes","16,256","--runs","15","--batch","1000","--output"])
        .arg(&report).output().expect("full benchmark failed to launch");
    assert!(out.status.success(),"full benchmark: {} {}",String::from_utf8_lossy(&out.stdout),String::from_utf8_lossy(&out.stderr));
    let checker=r#"
import hashlib,json,math,statistics,subprocess,sys
from experiments.bench.data import make_rows
with open(sys.argv[1]) as f: p=json.load(f)
assert p['complete'] is True and p['protocol_run_count_met'] is True
assert p['commit']==subprocess.check_output(['git','rev-parse','HEAD'],text=True).strip()
assert p['runner']=='GitHub Actions' and p['protocol_location_met'] is False
assert p['runs_per_cell']==15 and len(p['cells'])==4
assert {(c['rows'],c['value_bytes'],c['batch']) for c in p['cells']}=={(n,w,1000) for n in (10000,100000) for w in (16,256)}
for c in p['cells']:
    d=hashlib.sha256()
    for k,v in make_rows(c['rows'],p['seed'],c['value_bytes']):
        k=k.encode('utf8')
        d.update(len(k).to_bytes(4,'little')+k+len(v).to_bytes(4,'little')+v)
    assert c['digest']==d.hexdigest()
    for name,sync in [('sqlite','FULL'),('opdb-lsm','every_batch')]:
        rs=c['samples'][name]
        assert len(rs)==15
        for i,r in enumerate(rs):
            assert r['round']==i and r['verified'] is True and r['rows']==c['rows'] and r['batch']==1000 and r['sync']==sync
            assert r['order']==(['sqlite','opdb-lsm'] if i%2==0 else ['opdb-lsm','sqlite'])
            assert all(type(r[k]) in (int,float) and math.isfinite(r[k]) and r[k]>=0 for k in ('insert_ms','close_ms'))
            if name=='sqlite': assert r['journal_mode']=='WAL'
            else: assert r['distinct_keys']==c['rows']
        for field,values in [('insert',[r['insert_ms'] for r in rs]),('insert_plus_close',[r['insert_ms']+r['close_ms'] for r in rs])]:
            summary=c['summary'][name][field]
            assert summary['runs']==values and summary['median_ms']==statistics.median(values) and summary['min_ms']==min(values) and summary['max_ms']==max(values)
    print('LSM_FULL_CELL='+json.dumps(c,separators=(',',':')),flush=True)
meta={k:v for k,v in p.items() if k!='cells'}
print('LSM_FULL_META='+json.dumps(meta,separators=(',',':')),flush=True)
print('LSM_FULL_120_VERIFIED_RUNS_PASS',flush=True)
"#;
    let verified=Command::new("python").current_dir(&root).arg("-c").arg(checker)
        .arg(&report).output().expect("report validation failed to launch");
    assert!(verified.status.success(),"report validation: {}",String::from_utf8_lossy(&verified.stderr));
    print!("{}",String::from_utf8_lossy(&verified.stdout));
}
