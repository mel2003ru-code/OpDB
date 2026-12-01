use opdb_core::btree::BTree;
use std::collections::BTreeMap;

#[test]
fn independently_shuffled_delete_and_reinsert_matches_map() {
    let mut tree = BTree::new(11).unwrap();
    let mut model = BTreeMap::new();
    let keys: Vec<Vec<u8>> = (0..701_u64).map(|i| {
        let mut key = vec![(i.wrapping_mul(37) % 251) as u8; (i % 19 + 1) as usize];
        key.extend_from_slice(&i.to_be_bytes());
        key
    }).collect();
    for (i, key) in keys.iter().enumerate() {
        let value = (i.wrapping_mul(17) as u32).to_le_bytes().to_vec();
        assert_eq!(tree.insert(key.clone(), value.clone()), model.insert(key.clone(), value));
    }
    let mut order: Vec<_> = (0..keys.len()).collect();
    let mut state = 0x206D_E1E7_u64;
    for i in (1..order.len()).rev() {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        order.swap(i, state as usize % (i + 1));
    }
    for (step, index) in order.into_iter().enumerate() {
        let key = &keys[index];
        assert_eq!(tree.remove(key), model.remove(key));
        assert_eq!(tree.len(), model.len());
        let expected: Vec<_> = model.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        assert_eq!(tree.entries(), expected);
        if step % 31 == 0 {
            assert_eq!(tree.range(None, None), expected);
            let missing = [255, (step >> 8) as u8, step as u8];
            assert_eq!(tree.remove(&missing), None);
        }
    }
    assert!(tree.is_empty());
    for key in keys.iter().step_by(13) {
        assert_eq!(tree.insert(key.clone(), vec![42]), None);
    }
    assert_eq!(tree.len(), keys.iter().step_by(13).count());
    assert!(tree.entries().windows(2).all(|pair| pair[0].0 < pair[1].0));
    println!("REVIEW_DELETE_PROBE_PASS degree=11 original_keys=701 shuffled_removals=701 reinsert_stride=13");
}
