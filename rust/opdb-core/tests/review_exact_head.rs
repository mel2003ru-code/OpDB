//! Independent exact-head check for one-row backlog update PR #225.
use opdb_core::btree_disk::{DiskPage, encode, decode, PageError};

#[test]
fn unchanged_engine_keeps_durable_page_bytes_detects_mutation() {
    let a = DiskPage {
        id: 33, generation: 42, children: vec![],
        entries: vec![
            (Vec::new(), vec![255, 0, 7]),
            (vec![0, 1, 2, 255], vec![3; 17]),
            (vec![255], vec![]),
        ],
    };
    let bytes = encode(&a).unwrap();
    assert_eq!(decode(&bytes).unwrap(), a);
    let mut broken = bytes;
    broken[76] ^= 0x4;
    assert_eq!(decode(&broken), Err(PageError::Checksum));
    let zero_gen = DiskPage { generation: 0, ..a };
    assert_eq!(encode(&zero_gen), Err(PageError::Malformed));
}
