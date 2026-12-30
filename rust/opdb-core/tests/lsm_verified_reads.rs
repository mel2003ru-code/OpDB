//! Verified point reads through the full LSM handle, independent of the file reader.
use opdb_core::lsm::{db::Db, SyncPolicy};
use opdb_core::{Error, Op};
use std::{collections::BTreeMap, fs, path::PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("opdb-verified-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn open(&self) -> Db {
        Db::open(&self.0, SyncPolicy::EveryBatch).unwrap()
    }
}
impl Drop for Temp {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

#[test]
fn one_budget_across_tables_eviction_reconfiguration_and_reopen() {
    let dir = Temp::new("budget");
    let mut db = dir.open();
    let mut want = BTreeMap::new();
    db.configure_block_cache(16_384).unwrap();
    for generation in 0..3u8 {
        let mut ops = Vec::new();
        for n in 0..160u16 {
            let k = [generation, 0xff, n as u8].to_vec();
            let v = vec![n as u8; 257];
            ops.push(Op::Put(k.clone(), v.clone()));
            want.insert(k, v);
        }
        db.write_batch(&ops).unwrap();
        db.flush().unwrap();
        assert_eq!(db.block_cache_stats(), (0, 0, 0));
        for (k, v) in &want {
            assert_eq!(db.try_get(k).unwrap().as_ref(), Some(v));
            assert!(db.block_cache_stats().2 <= 16_384);
        }
        let (hits, misses, bytes) = db.block_cache_stats();
        assert!(hits > 0 && misses > 1 && bytes > 0);
    }
    for bytes in [1, 0] {
        db.configure_block_cache(bytes).unwrap();
        for _ in 0..2 {
            assert_eq!(db.try_get(&[2, 255, 0]).unwrap(), Some(vec![0; 257]));
        }
        assert_eq!(db.block_cache_stats(), (0, if bytes == 0 { 0 } else { 2 }, 0));
    }
    db.close().unwrap();
    assert!(matches!(db.configure_block_cache(10), Err(Error::Closed)));
    let db = dir.open();
    for (k, v) in want {
        assert_eq!(db.try_get(&k).unwrap(), Some(v));
    }
    assert_eq!(db.block_cache_stats(), (0, 0, 0));
}

#[test]
fn cached_entries_obey_overwrites_tombstones_and_compaction() {
    let dir = Temp::new("visibility");
    let mut db = dir.open();
    db.put(b"", b"old").unwrap();
    db.put(b"k", b"v").unwrap();
    db.put(b"z", &[3; 8300]).unwrap();
    db.flush().unwrap();
    db.configure_block_cache(65536).unwrap();
    assert_eq!(db.try_get(b"").unwrap(), Some(b"old".to_vec()));
    assert_eq!(db.try_get(b"k").unwrap(), Some(b"v".to_vec()));
    assert_eq!(db.try_get(b"j").unwrap(), None);
    assert_eq!(db.block_cache_stats().0, 2);
    db.put(b"", b"").unwrap();
    db.delete(b"k").unwrap();
    assert_eq!(db.try_get(b"").unwrap(), Some(vec![]));
    assert_eq!(db.try_get(b"k").unwrap(), None);
    db.flush().unwrap();
    for _ in 0..2 {
        assert_eq!(db.try_get(b"k").unwrap(), None);
        assert_eq!(db.try_get(b"").unwrap(), Some(vec![]));
        assert_eq!(db.try_get(b"z").unwrap(), Some(vec![3; 8300]));
    }
    assert!(db.block_cache_stats().0 > 0);
    db.compact().unwrap();
    assert_eq!(db.block_cache_stats(), (0, 0, 0));
    assert_eq!(db.try_get(b"k").unwrap(), None);
    assert_eq!(db.try_get(b"").unwrap(), Some(vec![]));
    assert_eq!(db.try_get(b"z").unwrap(), Some(vec![3; 8300]));
    assert!(db.block_cache_stats().2 > 0);
    db.delete(b"").unwrap();
    db.delete(b"z").unwrap();
    db.flush().unwrap();
    db.compact().unwrap();
    assert_eq!(db.table_count(), 0);
    assert!(db.scan_all(b"").unwrap().is_empty());
    assert_eq!(db.block_cache_stats(), (0, 0, 0));
}

#[test]
fn warmed_cache_cannot_mask_bad_input_to_scans_and_compaction() {
    for mode in ["compact", "prefix", "scan"] {
        let dir = Temp::new(mode);
        let mut db = dir.open();
        db.put(b"a", b"first").unwrap();
        db.flush().unwrap();
        db.put(b"z", b"last").unwrap();
        db.flush().unwrap();
        db.configure_block_cache(8192).unwrap();
        for _ in 0..2 {
            assert_eq!(db.try_get(b"a").unwrap(), Some(b"first".to_vec()));
        }
        assert!(db.block_cache_stats().0 > 0);
        let file = dir.0.join("sst-00000001.sst");
        let mut bytes = fs::read(&file).unwrap();
        bytes[0] ^= 0x80;
        fs::write(&file, &bytes).unwrap();
        let err = match mode {
            "compact" => db.compact().unwrap_err(),
            "prefix" => db.scan_limit(b"a", 1).unwrap_err(),
            _ => db.scan_all(b"").unwrap_err(),
        };
        assert!(matches!(err, Error::Corrupt { .. }));
        assert_eq!(db.table_count(), 2);
        // The failing block has been evicted and cannot be re-admitted.
        for _ in 0..2 {
            assert!(matches!(db.try_get(b"a"), Err(Error::Corrupt { .. })));
        }
        assert_eq!(fs::read(&file).unwrap(), bytes);
        db.close().unwrap();
        let mut db = dir.open();
        db.configure_block_cache(8192).unwrap();
        assert!(matches!(db.try_get(b"a"), Err(Error::Corrupt { .. })));
    }
}

#[test]
fn full_cache_can_switch_to_repeated_lower_keys() {
    let dir = Temp::new("shift");
    let mut db = dir.open();
    let ops: Vec<_> = (0u8..10).map(|i| Op::Put(vec![i], vec![i; 3000])).collect();
    db.write_batch(&ops).unwrap();
    db.flush().unwrap();
    db.configure_block_cache(6400).unwrap(); // Two single-entry blocks.
    for i in [8, 9, 0, 1, 0, 1] {
        assert_eq!(db.try_get(&[i]).unwrap(), Some(vec![i; 3000]));
        assert!(db.block_cache_stats().2 <= 6400);
    }
    let (hits, misses, _) = db.block_cache_stats();
    assert_eq!((hits, misses), (2, 4));
}
