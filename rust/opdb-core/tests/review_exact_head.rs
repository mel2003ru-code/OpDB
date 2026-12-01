use opdb_core::btree::BTree;
use std::collections::BTreeMap;

#[test]
fn odd_degree_and_uneven_binary_keys_match_independent_map() {
    let mut tree = BTree::new(7).unwrap();
    let mut oracle = BTreeMap::new();
    let mut state = 0xD1CE_BA5E_u32;
    let mut trace = vec![vec![], vec![0], vec![0, 0], vec![255; 1024]];
    for i in 0..700u32 {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let len = (state as usize % 47) + 1;
        let mut key = Vec::with_capacity(len + 4);
        key.extend_from_slice(&((i * 13) % 97).to_be_bytes());
        key.extend((0..len).map(|j| (state.rotate_left((j % 31) as u32) >> 11) as u8));
        trace.push(key);
    }
    for (i, key) in trace.into_iter().enumerate() {
        let value = (0..(i % 19)).map(|j| (j as u8).wrapping_mul(17)).collect::<Vec<_>>();
        let expected = oracle.insert(key.clone(), value.clone());
        assert_eq!(tree.insert(key.clone(), value), expected);
        assert_eq!(tree.entries(), oracle.iter().map(|(k, v)| (k.clone(), v.clone())).collect::<Vec<_>>());
        assert_eq!(tree.len(), oracle.len());
        assert_eq!(tree.get(&key), oracle.get(&key).map(Vec::as_slice));
    }
}
