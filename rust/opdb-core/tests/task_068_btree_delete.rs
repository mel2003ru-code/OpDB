use opdb_core::btree::BTree;
use std::collections::BTreeMap;

fn assert_same(tree: &BTree, model: &BTreeMap<Vec<u8>, Vec<u8>>) {
    let expected: Vec<_> = model.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    assert_eq!(tree.len(), model.len());
    assert_eq!(tree.entries(), expected);
    for (key, value) in model {
        assert_eq!(tree.get(key), Some(value.as_slice()));
    }
    assert_eq!(tree.range(None, None), expected);
}

#[test]
fn deletion_matches_ordered_model_through_splits_and_root_contraction() {
    for degree in [2, 3, 7] {
        let mut tree = BTree::new(degree).unwrap();
        let mut model = BTreeMap::new();
        let keys: Vec<Vec<u8>> = (0..401_u16)
            .map(|n| if n == 0 { Vec::new() } else { n.to_be_bytes().to_vec() })
            .collect();
        for (i, key) in keys.iter().enumerate() {
            let value = (i as u32).to_be_bytes().to_vec();
            tree.insert(key.clone(), value.clone());
            model.insert(key.clone(), value);
            if i % 19 == 0 { assert_same(&tree, &model); }
        }
        assert_same(&tree, &model);

        for (step, index) in (0..keys.len()).rev().enumerate() {
            let key = &keys[index];
            assert_eq!(tree.remove(key), model.remove(key));
            assert_same(&tree, &model);
            if step % 7 == 0 {
                let missing = [255, (step >> 8) as u8, step as u8];
                assert_eq!(tree.remove(&missing), None);
                assert_same(&tree, &model);
            }
        }
        assert!(tree.is_empty());
        tree.insert(vec![0], vec![9]);
        assert_eq!(tree.get(&[0]), Some(&[9][..]));
    }
}

#[test]
fn replacement_then_delete_returns_current_value_and_handles_empty_key() {
    let mut tree = BTree::new(2).unwrap();
    assert_eq!(tree.insert(Vec::new(), vec![1]), None);
    assert_eq!(tree.insert(Vec::new(), vec![2]), Some(vec![1]));
    assert_eq!(tree.remove(&[]), Some(vec![2]));
    assert_eq!(tree.remove(&[]), None);
    assert!(tree.is_empty());
}

#[test]
fn shuffled_removals_preserve_tree_for_reinsertion() {
    let mut tree = BTree::new(2).unwrap();
    let mut model = BTreeMap::new();
    let keys: Vec<Vec<u8>> = (0..256_u16).map(|n| n.to_le_bytes().to_vec()).collect();
    for (i, key) in keys.iter().enumerate() {
        let value = vec![(i % 251) as u8; i % 17];
        tree.insert(key.clone(), value.clone());
        model.insert(key.clone(), value);
    }
    let mut order: Vec<_> = (0..keys.len()).collect();
    let mut state = 0xD311_2026_u64;
    for i in (1..order.len()).rev() {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        order.swap(i, (state as usize) % (i + 1));
    }
    for index in order {
        let key = &keys[index];
        assert_eq!(tree.remove(key), model.remove(key));
        assert_same(&tree, &model);
    }
    for (i, key) in keys.iter().enumerate() {
        let value = (i as u32).to_le_bytes().to_vec();
        assert_eq!(tree.insert(key.clone(), value.clone()), None);
        model.insert(key.clone(), value);
    }
    assert_same(&tree, &model);
}
