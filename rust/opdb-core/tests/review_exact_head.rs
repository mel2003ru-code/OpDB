//! Independent archival check and baseline v0 CRC fixture for TASK-088.
use opdb_core::btree_disk::{self, DiskPage};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[test]
fn archived_measurements_and_independent_v0_page_bytes() {
    let page=DiskPage {
        id: 17, generation: 9,
        entries: vec![(vec![],vec![0,255]),(vec![0x80],vec![]),(vec![255,0],vec![1,2,3])],
        children: vec![11,12,13,14],
    };
    let encoded=btree_disk::encode(&page).unwrap();
    let script=r#"
import json,sys,struct,zlib,statistics
r=json.load(open(sys.argv[1],encoding='utf-8'))
assert r['candidate_sha']=='0cabfc60f93cbec503d7501bf563d12985c97bf6'
for name,rows,seed,sizes,medians in [
 ('TASK_087_OFFICIAL_JSON',180,87021,[16,256],[(2935341,228147508),(3081829,225036571)]),
 ('TASK_087_REVIEW_JSON',72,87099,[32],[(3081017,121667857)])]:
    report=r[name]
    assert (report['rows'],report['seed'],report['rounds'],report['updates'])==(rows,seed,15,20)
    assert report['machine']['git_sha']==r['candidate_sha']
    assert [c['value_bytes'] for c in report['results']]==sizes
    for cell,expected in zip(report['results'],medians):
        for i,engine in enumerate(('sqlite','rust')):
            runs=cell['raw_pairs'][engine]
            assert len(runs)==15
            totals=[]
            for run in runs:
                calls=run['raw_call_ns']
                assert len(calls)==20 and all(t>0 for t in calls)
                assert sum(calls)==run['elapsed_ns']
                assert run['count']==rows and run['digest']==cell['oracle']['digest']
                assert run['p95_ns']==sorted(calls)[18] and run['p99_ns']==max(calls)
                if engine=='rust':
                    assert run['pages_appended']==[3 if rows==180 else 2]*20
                totals.append(sum(calls))
            assert statistics.median(totals)==expected[i]
assert zlib.crc32(b'123456789')==0xcbf43926
# Reconstruct the entire page independently from the documented v0 layout.
payload=struct.pack('<4Q',11,12,13,14)
for k,v in [(b'',b'\x00\xff'),(b'\x80',b''),(b'\xff\x00',b'\x01\x02\x03')]:
    payload+=struct.pack('<HH',len(k),len(v))+k+v
expected=struct.pack('<8sIB3xQQHHI',b'OPDBBT0\0',0,2,17,9,3,4,len(payload))+payload
expected=expected.ljust(4092,b'\0')
expected+=struct.pack('<I',zlib.crc32(expected))
assert sys.stdin.buffer.read()==expected
print('TASK_088_V0_BASELINE_CRC='+expected[-4:].hex())
print('TASK_087_ARCHIVE_CHECK_PASS')
"#;
    let raw=PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/benchmarks/TASK-087-raw.json");
    let mut child=Command::new("python3").arg("-c").arg(script).arg(raw)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().unwrap();
    child.stdin.take().unwrap().write_all(&encoded).unwrap();
    let out=child.wait_with_output().unwrap();
    assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));
    print!("{}",String::from_utf8_lossy(&out.stdout));
    assert_eq!(btree_disk::decode(&encoded).unwrap(),page);
}
