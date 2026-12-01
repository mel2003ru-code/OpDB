#[cfg(target_os = "linux")]
#[test]
fn actual_partial_write_failure() {
    use opdb_core::lsm::{db::Db,SyncPolicy};
    use opdb_core::Error;
    use std::{fs,path::PathBuf,process::Command};
    if let Some(dir)=std::env::var_os("OPDB_REVIEW_CHILD") {
        let dir=PathBuf::from(dir);
        let mut db=Db::open(&dir,SyncPolicy::EveryBatch).unwrap();
        db.put(b"ack",b"before").unwrap();
        let log=dir.join("wal-00000001.log");
        let offset=fs::metadata(&log).unwrap().len();
        let e=db.put(b"large",&vec![7;16384]).unwrap_err();
        match e {
            Error::Io(e)=>assert_eq!(e.raw_os_error(),Some(27),"expected Linux EFBIG: {e:?}"),
            other=>panic!("expected real IO failure: {other:?}"),
        }
        let partial=fs::metadata(&log).unwrap().len();
        assert!(partial>offset && partial<offset+16384);
        assert!(matches!(db.put(b"bad",b"no"),Err(Error::Closed)));
        assert!(matches!(db.flush(),Err(Error::Closed)));
        drop(db);
        let mut db=Db::open(&dir,SyncPolicy::EveryBatch).unwrap();
        assert_eq!(db.torn_tail(),Some(offset));
        assert_eq!(db.try_get(b"ack").unwrap(),Some(b"before".to_vec()));
        assert_eq!(db.try_get(b"large").unwrap(),None);
        db.repair().unwrap();
        db.put(b"after",b"ok").unwrap();
        db.close().unwrap();drop(db);
        let db=Db::open(&dir,SyncPolicy::EveryBatch).unwrap();
        assert_eq!(db.scan_all(b"").unwrap(),vec![
            (b"ack".to_vec(),b"before".to_vec()),
            (b"after".to_vec(),b"ok".to_vec())]);
        println!("ACTUAL_EFBIG_PROBE_PASS");
        return;
    }
    let dir=std::env::temp_dir().join(format!("opdb-review-058-{}",std::process::id()));
    fs::create_dir(&dir).unwrap();
    let output=Command::new("bash")
        .args(["-c","trap '' XFSZ; ulimit -f 1 || exit 99; exec \"$@\"","opdb-review"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact","actual_partial_write_failure","--nocapture"])
        .env("OPDB_REVIEW_CHILD",&dir).output().unwrap();
    let stdout=String::from_utf8_lossy(&output.stdout);
    let stderr=String::from_utf8_lossy(&output.stderr);
    println!("{stdout}\n{stderr}");
    let _=fs::remove_dir_all(&dir);
    assert!(output.status.success() && stdout.contains("ACTUAL_EFBIG_PROBE_PASS"),
        "child did not exercise a real EFBIG");
}
