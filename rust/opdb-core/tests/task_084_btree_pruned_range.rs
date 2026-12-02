#![cfg(unix)]
use opdb_core::btree_persistent::{Mutation, PersistentBTree, PersistentError};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static N: AtomicU64 = AtomicU64::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let n = N.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "opdb-task084-{}-{n}", std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn pages(&self) -> PathBuf { self.0.join("pages") }
    fn root(&self) -> PathBuf { self.0.join("manifest") }
}
impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn compare(
    db: &mut PersistentBTree, model: &BTreeMap<Vec<u8>, Vec<u8>>,
    low: Option<&[u8]>, high: Option<&[u8]>,
) {
    let want: Vec<_> = model.iter()
        .filter(|(k, _)| low.is_none_or(|v| k.as_slice() >= v)
            && high.is_none_or(|v| k.as_slice() <= v))
        .map(|(k, v)| (k.clone(), v.clone())).collect();
    assert_eq!(db.range(low, high).unwrap(), want,
        "range lower={low:?}, upper={high:?}");
}

#[test]
fn binary_bounds_separators_and_restarts_match_independent_map() {
    let f = Fixture::new();
    let mut db = PersistentBTree::create(f.pages(), f.root()).unwrap();
    let mut map = BTreeMap::<Vec<u8>, Vec<u8>>::new();
    let mut ops = Vec::new();
    for i in 0..=127u8 {
        let key = if i == 0 { Vec::new() } else { vec![i, 0, 0xff] };
        let value = if i % 11 == 0 { Vec::new() } else { vec![i; (i % 53) as usize] };
        ops.push(Mutation::Put(key.clone(), value.clone()));
        map.insert(key, value);
    }
    assert_eq!(db.batch(&ops).unwrap(), map.len());
    drop(db);
    db = PersistentBTree::open(f.pages(), f.root()).unwrap();
    for (lo, hi) in [
        (None, None),
        (Some(vec![]), Some(vec![])),
        (Some(vec![0]), Some(vec![5])),
        (Some(vec![20, 0, 255]), Some(vec![20, 0, 255])),
        (Some(vec![21]), Some(vec![99])),
        (Some(vec![127, 0, 255]), Some(vec![250])),
        (Some(vec![240]), Some(vec![255])),
        (Some(vec![250]), Some(vec![0])),
    ] {
        compare(&mut db, &map, lo.as_deref(), hi.as_deref());
    }

    let mut extra = Vec::new();
    for i in (0..=127u8).step_by(4) {
        let key = if i == 0 { Vec::new() } else { vec![i, 0, 0xff] };
        map.remove(&key);
        extra.push(Mutation::Delete(key));
    }
    for i in (1..=127u8).step_by(7) {
        let key = vec![i, 0, 0xff];
        let value = vec![0xAA; 64];
        map.insert(key.clone(), value.clone());
        extra.push(Mutation::Put(key, value));
    }
    db.batch(&extra).unwrap();
    drop(db);
    let mut db = PersistentBTree::open(f.pages(), f.root()).unwrap();
    let ordered: Vec<_> = map.iter().map(|(k,v)| (k.clone(),v.clone())).collect();
    assert_eq!(db.entries().unwrap(), ordered);
    let mut seed = 0x72A1_BB23_C9D4_0187u64;
    for _ in 0..512 {
        seed ^= seed << 7;
        seed ^= seed >> 9;
        seed ^= seed << 8;
        let lo = vec![(seed & 255) as u8];
        let hi = vec![((seed >> 24) & 255) as u8];
        compare(&mut db, &map, Some(&lo), Some(&hi));
    }
}

#[test]
fn corrupt_visited_root_poisoned_range_must_reject_followup_writes() {
    let f = Fixture::new();
    let mut db = PersistentBTree::create(f.pages(), f.root()).unwrap();
    db.batch(&(0..48u8).map(|i|
        Mutation::Put(vec![i], vec![i; 16])
    ).collect::<Vec<_>>()).unwrap();
    let mut file = OpenOptions::new().write(true).open(f.pages()).unwrap();
    let root_offset = fs::metadata(f.pages()).unwrap().len() - 4096;
    file.seek(SeekFrom::Start(root_offset + 40)).unwrap();
    file.write_all(&[0xAC]).unwrap();
    file.sync_all().unwrap();
    drop(file);
    assert!(db.range(Some(&[1]), Some(&[3])).is_err());
    assert!(matches!(
        db.put(vec![55], vec![12]),
        Err(PersistentError::Poisoned)
    ));
    drop(db);
    assert!(PersistentBTree::open(f.pages(), f.root()).is_err());
    assert!(f.pages().exists() && f.root().exists());
}
