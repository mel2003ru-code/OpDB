use opdb_core::lsm::sstable::{write_sstable, SsTable, Entry};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!("opdb-sst-sweep-{}-{}",
            std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

#[test]
fn every_byte_of_three_blocks_is_checked() {
    let dir = Temp::new();
    let src = dir.0.join("original.sst");
    let bad = dir.0.join("damaged.sst");
    let entries: Vec<Entry> = vec![
        (vec![0], Some(vec![17; 2100])),
        (vec![1], Some(vec![34; 2100])),
        (vec![2], Some(vec![51; 2100])),
        (vec![3], None),
        (vec![255], Some(vec![])),
    ];
    write_sstable(&src, &entries).unwrap();
    let original = fs::read(&src).unwrap();
    let table = SsTable::open(&src).unwrap();
    assert_eq!(table.iter_all().unwrap(), entries);
    drop(table);
    // Inspect the encoded index count to ensure the fixture actually spans three blocks.
    let footer = original.len() - 36;
    let index = u64::from_le_bytes(original[footer + 12..footer + 20].try_into().unwrap()) as usize;
    assert_eq!(u32::from_le_bytes(original[index..index + 4].try_into().unwrap()), 3);
    let absent: &[&[u8]] = &[b"", &[0, 1], &[2, 1], &[255, 255]];
    let mut opens_rejected = 0;
    let mut reads_rejected = 0;
    let mut checked = 0;
    let mut mutated = original.clone();
    for pos in 0..original.len() {
        let mask = 1u8 << (pos % 8);
        mutated[pos] ^= mask;
        fs::write(&bad, &mutated).unwrap();
        mutated[pos] ^= mask;
        checked += 1;
        match SsTable::open(&bad) {
            Err(_) => opens_rejected += 1,
            Ok(t) => {
                // A successful point read is allowed only if its answer is exact.
                for (key, value) in &entries {
                    if let Ok(actual) = t.get(key) {
                        assert_eq!(actual, Some(value.clone()), "byte {pos}, key {key:?}");
                    }
                }
                for key in absent {
                    if let Ok(actual) = t.get(key) {
                        assert_eq!(actual, None, "byte {pos}, invented key {key:?}");
                    }
                }
                assert!(t.iter_all().is_err(), "byte {pos} was not detected by full read");
                reads_rejected += 1;
            }
        }
    }
    assert_eq!(mutated, original);
    assert_eq!(checked, original.len());
    assert_eq!(opens_rejected + reads_rejected, checked);
    assert!(opens_rejected > 0 && reads_rejected > 0);
    eprintln!("SST_FULL_SWEEP bytes={checked} open_rejects={opens_rejected} full_read_rejects={reads_rejected}");
}
