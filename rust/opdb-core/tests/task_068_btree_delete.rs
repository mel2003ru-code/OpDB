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
