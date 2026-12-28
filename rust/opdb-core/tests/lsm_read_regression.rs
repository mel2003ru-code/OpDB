use opdb_core::{alpha_cli, Error};
use opdb_core::lsm::{db::Db, sstable::{write_sstable, SsTable}, wal::read_wal, SyncPolicy};
use std::{collections::BTreeMap, fs, path::PathBuf, time::Instant};

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("opdb-read-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

#[test]
fn matching_first_key_does_not_hide_malformed_second_entry() {
    let dir = Temp::new("tail");
    let path = dir.0.join("table");
    write_sstable(&path, &[(vec![1], Some(vec![9])), (vec![2], None)]).unwrap();
    let mut bytes = fs::read(&path).unwrap();
    // Two entries, lengths 11 and 10. Duplicate the first key and repair the CRC.
    bytes[20] = 1;
    let mut crc = !0u32;
    for b in &bytes[..21] {
        crc ^= *b as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    bytes[21..25].copy_from_slice(&(!crc).to_le_bytes());
    fs::write(&path, bytes).unwrap();
    for budget in [0, 65536] {
        let mut table = SsTable::open(&path).unwrap();
        table.configure_block_cache(budget).unwrap();
        assert!(matches!(table.get(&[1]), Err(Error::Corrupt { .. })));
    }
}

#[test]
fn prefix_merges_tables_and_replayed_tombstones() {
    let dir = Temp::new("prefix");
    let mut db = Db::open(&dir.0, SyncPolicy::Never).unwrap();
    db.put(&[255], &[4]).unwrap();
    db.put(&[255, 0], &[5]).unwrap();
    db.put(&[254], &[6]).unwrap();
    db.flush().unwrap();
    db.delete(&[255]).unwrap();
    db.put(&[255, 0], &[7]).unwrap();
    db.put(&[255, 255], &[8]).unwrap();
    db.close().unwrap();
    for verb in ["scan", "scan-prefix"] {
        let mut out = Vec::new();
        alpha_cli::run(&[verb.into(), dir.0.to_str().unwrap().into(), "ff".into()], &mut out).unwrap();
        assert_eq!(out, b"ENTRY ff00 07\nENTRY ffff 08\nEND\n");
    }
}

#[test]
fn reopen_repair_append_and_corrupt() {
    let dir = Temp::new("wal");
    let log = dir.0.join("wal-00000001.log");
    let mut db = Db::open(&dir.0, SyncPolicy::Never).unwrap();
    assert!(read_wal(&log).unwrap().batches.is_empty());
    let mut model = BTreeMap::new();
    for n in 0u32..2000 {
        let key = (n % 1709).to_be_bytes().to_vec();
        let val = n.to_le_bytes().to_vec();
        db.put(&key, &val).unwrap();
        model.insert(key, val);
    }
    db.close().unwrap();
    let expected: Vec<_> = model.into_iter().collect();
    let mut times = Vec::new();
    for _ in 0..20 {
        let start = Instant::now();
        let mut db = Db::open(&dir.0, SyncPolicy::Never).unwrap();
        times.push(start.elapsed().as_nanos());
        assert_eq!(db.scan_all(b"").unwrap(), expected);
        db.close().unwrap();
    }
    times.sort_unstable();
    println!("wal_bytes={} median_ns={}", fs::metadata(&log).unwrap().len(), (times[9]+times[10])/2);
    let mut db = Db::open(&dir.0, SyncPolicy::Never).unwrap();
    db.put(b"extra", b"tail").unwrap();
    db.close().unwrap();
    let mut bytes = fs::read(&log).unwrap();
    bytes.pop();
    fs::write(&log, bytes).unwrap();
    let mut db = Db::open(&dir.0, SyncPolicy::Never).unwrap();
    assert!(db.torn_tail().is_some());
    assert_eq!(db.scan_all(b"").unwrap(), expected);
    assert!(matches!(db.put(b"x", b"y"), Err(Error::TailNotRepaired)));
    db.repair().unwrap();
    db.put(b"x", b"y").unwrap();
    db.close().unwrap();
    let mut db = Db::open(&dir.0, SyncPolicy::Never).unwrap();
    assert_eq!(db.try_get(b"x").unwrap(), Some(b"y".to_vec()));
    db.close().unwrap();
    let mut bytes = fs::read(&log).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&log, bytes).unwrap();
    assert!(matches!(Db::open(&dir.0, SyncPolicy::Never), Err(Error::Corrupt { .. })));
}
