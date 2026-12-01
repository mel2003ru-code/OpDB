use opdb_core::btree_disk::{decode, encode, DiskPage, PageError, PAGE_SIZE};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::time::{SystemTime, UNIX_EPOCH};

fn leaf(id: u64, entries: Vec<(Vec<u8>, Vec<u8>)>) -> DiskPage {
    DiskPage { id, generation: 3, entries, children: Vec::new() }
}

fn reseal(bytes: &mut [u8; PAGE_SIZE]) {
    let mut crc = !0u32;
    for &byte in &bytes[..PAGE_SIZE - 4] {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0xEDB_88320 } else { crc >> 1 };
        }
    }
    bytes[PAGE_SIZE - 4..].copy_from_slice(&(!crc).to_le_bytes());
}

#[test]
fn independent_sorted_model_roundtrips_binary_and_duplicate_updates() {
    let mut reference = BTreeMap::new();
    reference.insert(Vec::new(), vec![0, 255]);
    for i in (0u16..120).rev() {
        let key = i.to_be_bytes().to_vec();
        reference.insert(key.clone(), vec![i as u8, 255, 0]);
        if i % 9 == 0 {
            reference.insert(key, vec![]);
        }
    }
    let expected: Vec<_> = reference.into_iter().collect();
    let page = leaf(1, expected.clone());
    let bytes = encode(&page).unwrap();
    assert_eq!(bytes.len(), PAGE_SIZE);
    assert_eq!(decode(&bytes).unwrap().entries, expected);
    assert_eq!(encode(&decode(&bytes).unwrap()).unwrap(), bytes);
    assert_eq!(&bytes[..8], b"OPDBBT0\0");
    assert_eq!(&bytes[8..12], &0u32.to_le_bytes());
    assert_eq!(&bytes[16..24], &1u64.to_le_bytes());
}

#[test]
fn internal_nodes_and_empty_leaf_roundtrip() {
    let parent = DiskPage {
        id: 8, generation: 9,
        entries: vec![(b"b".to_vec(), b"x".to_vec()), (b"m".to_vec(), b"y".to_vec())],
        children: vec![2, 4, 7],
    };
    assert_eq!(decode(&encode(&parent).unwrap()).unwrap(), parent);
    assert_eq!(decode(&encode(&leaf(1, vec![])).unwrap()).unwrap(), leaf(1, vec![]));
}

#[test]
fn every_single_byte_corruption_is_detected() {
    let pristine = encode(&leaf(1, vec![(b"k".to_vec(), b"v".to_vec())])).unwrap();
    for offset in 0..PAGE_SIZE {
        let mut damaged = pristine;
        damaged[offset] ^= 0x80;
        assert!(decode(&damaged).is_err(), "undetected flip at {offset}");
    }
    assert_eq!(decode(&pristine[..PAGE_SIZE - 1]), Err(PageError::BadLength));
}

#[test]
fn rejects_oversize_unsorted_duplicate_and_bad_child_pages() {
    assert_eq!(encode(&leaf(1, vec![(vec![0], vec![7; PAGE_SIZE])])), Err(PageError::TooLarge));
    assert_eq!(encode(&leaf(1, vec![(b"z".to_vec(), vec![]), (b"a".to_vec(), vec![])])), Err(PageError::Malformed));
    assert_eq!(encode(&leaf(1, vec![(b"k".to_vec(), vec![]), (b"k".to_vec(), vec![])])), Err(PageError::Malformed));
    let mut parent = leaf(2, vec![(b"m".to_vec(), vec![])]);
    parent.children = vec![3];
    assert_eq!(encode(&parent), Err(PageError::Malformed));
    parent.children = vec![2, 3];
    assert_eq!(encode(&parent), Err(PageError::Malformed));
}

#[test]
fn recomputed_crc_cannot_hide_semantically_invalid_pages() {
    let page = leaf(1, vec![(b"b".to_vec(), b"x".to_vec()), (b"z".to_vec(), vec![])]);
    let original = encode(&page).unwrap();
    let mut bad = original;
    bad[13] = 1; // reserved byte
    reseal(&mut bad);
    assert_eq!(decode(&bad), Err(PageError::Malformed));
    let mut bad = original;
    bad[40 + 4] = b'z'; // first key now equals second key
    reseal(&mut bad);
    assert_eq!(decode(&bad), Err(PageError::Malformed));
    let mut bad = original;
    bad[36..40].copy_from_slice(&u32::MAX.to_le_bytes());
    reseal(&mut bad);
    assert_eq!(decode(&bad), Err(PageError::Malformed));
    let mut bad = original;
    bad[8..12].copy_from_slice(&1u32.to_le_bytes());
    reseal(&mut bad);
    assert_eq!(decode(&bad), Err(PageError::UnsupportedVersion(1)));
}

#[test]
fn real_file_sync_close_and_reopen_reads_two_independent_pages() {
    let seed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let path = std::env::temp_dir().join(format!("opdb-page-{}-{seed}.bin", std::process::id()));
    let left = leaf(1, vec![(b"a".to_vec(), b"one".to_vec())]);
    let right = leaf(2, vec![(b"z".to_vec(), b"two".to_vec())]);
    let mut out = OpenOptions::new().write(true).create_new(true).open(&path).unwrap();
    out.write_all(&encode(&left).unwrap()).unwrap();
    out.write_all(&encode(&right).unwrap()).unwrap();
    out.sync_all().unwrap();
    drop(out);
    let mut file = File::open(&path).unwrap();
    let mut buf = [0u8; PAGE_SIZE];
    file.read_exact(&mut buf).unwrap();
    assert_eq!(decode(&buf).unwrap(), left);
    file.read_exact(&mut buf).unwrap();
    assert_eq!(decode(&buf).unwrap(), right);
    assert_eq!(file.metadata().unwrap().len(), (PAGE_SIZE * 2) as u64);
    drop(file);
    fs::remove_file(&path).unwrap();
}
