use opdb_core::btree::{BTree, BTreeError};
use std::collections::BTreeMap;

fn assert_matches_model(tree: &BTree, model: &BTreeMap<Vec<u8>, Vec<u8>>) {
    let expected: Vec<_> = model.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    assert_eq!(tree.entries(), expected);
    assert_eq!(tree.len(), model.len());
    for (key, value) in model {
        assert_eq!(tree.get(key), Some(value.as_slice()));
    }
}

fn exercise_trace(degree: usize, keys: Vec<Vec<u8>>) {
    let mut tree = BTree::new(degree).unwrap();
    let mut model = BTreeMap::new();
    for (i, key) in keys.into_iter().enumerate() {
        let value = if i % 7 == 0 { vec![] } else { vec![i as u8, 0, 255] };
        let expected_old = model.insert(key.clone(), value.clone());
        assert_eq!(tree.insert(key, value), expected_old);
        assert_matches_model(&tree, &model);
        assert_eq!(tree.get(b"missing"), model.get(b"missing".as_slice()).map(Vec::as_slice));
    }
}

#[test]
fn rejects_degrees_that_cannot_form_a_btree() {
    assert_eq!(BTree::new(1).unwrap_err(), BTreeError::InvalidDegree);
}

#[test]
fn empty_tree_has_no_entries_or_matches() {
    let tree = BTree::new(2).unwrap();
    assert_eq!(tree.len(), 0);
    assert_eq!(tree.get(b"absent"), None);
    assert!(tree.entries().is_empty());
}

#[test]
fn ascending_and_descending_insertions_force_multilevel_splits() {
    for degree in [2, 3, 5] {
        let ascending: Vec<_> = (0..180).map(|i| format!("k-{i:04}").into_bytes()).collect();
        let descending: Vec<_> = ascending.iter().cloned().rev().collect();
        exercise_trace(degree, ascending);
        exercise_trace(degree, descending);
    }
}

#[test]
fn deterministic_shuffled_binary_keys_and_replacements_match_reference() {
    let mut keys: Vec<Vec<u8>> = (0..120).map(|i| vec![(i * 37 % 251) as u8, (i >> 1) as u8]).collect();
    keys.push(vec![]);
    keys.push(vec![0, 255]);
    let mut state = 0x5eed_u32;
    for i in (1..keys.len()).rev() {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        keys.swap(i, state as usize % (i + 1));
    }
    let replacements: Vec<_> = keys.iter().take(24).cloned().collect();
    keys.extend(replacements);
    exercise_trace(4, keys);
}
