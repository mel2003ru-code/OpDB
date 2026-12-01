//! Independently authored exact-head probe for PR #224 (not part of the task PR).
use opdb_core::btree_disk::{decode, encode, DiskPage, PageError, PAGE_SIZE};
use std::collections::BTreeMap;

fn checksum_with_table(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, element) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if (c & 1) != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
        *element = c;
    }
    let mut crc = !0u32;
    for &byte in data {
        crc = (crc >> 8) ^ table[((crc as u8) ^ byte) as usize];
    }
    !crc
}

#[test]
fn different_seed_odd_length_trace_and_checksum_oracle() {
    let mut model = BTreeMap::<Vec<u8>, Vec<u8>>::new();
    let mut state = 0xa173_d34bu32;
    for i in 0..89u32 {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let key = vec![(state >> 17) as u8, (state >> 9) as u8, i as u8];
        let value = vec![0, (state >> 3) as u8, 255, (state >> 11) as u8, 42];
        model.insert(key, value);
    }
    model.insert(Vec::new(), Vec::new());
    let expected: Vec<_> = model.into_iter().collect();
    let page = DiskPage { id: 0x0102_0304_0506_0708, generation: 0x0102_0304_0506_0708, entries: expected.clone(), children: vec![] };
    let bytes = encode(&page).unwrap();
    let stored = u32::from_le_bytes(bytes[PAGE_SIZE - 4..].try_into().unwrap());
    assert_eq!(stored, checksum_with_table(&bytes[..PAGE_SIZE - 4]));
    assert_eq!(&bytes[16..24], &[8, 7, 6, 5, 4, 3, 2, 1]);
    assert_eq!(decode(&bytes).unwrap().entries, expected);
    let mut torn = bytes;
    torn[999] ^= 0x01;
    assert_eq!(decode(&torn), Err(PageError::Checksum));
}

#[test]
fn field_count_forgery_even_with_new_crc_never_becomes_empty_tree() {
    let page = DiskPage { id: 9, generation: 3, entries: vec![(b"key".to_vec(), b"value".to_vec())], children: vec![] };
    let mut bytes = encode(&page).unwrap();
    bytes[32..34].copy_from_slice(&0u16.to_le_bytes()); // forged empty leaf despite payload
    let crc = checksum_with_table(&bytes[..PAGE_SIZE - 4]);
    bytes[PAGE_SIZE - 4..].copy_from_slice(&crc.to_le_bytes());
    assert_eq!(decode(&bytes), Err(PageError::Malformed));
}
