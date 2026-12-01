use opdb_core::btree::BTree;
use std::collections::BTreeMap;

fn expected_range(
    model: &BTreeMap<Vec<u8>, Vec<u8>>,
    lower: Option<&[u8]>,
    upper: Option<&[u8]>,
) -> Vec<(Vec<u8>, Vec<u8>)> {
    if matches!((lower, upper), (Some(a), Some(b)) if a > b) {
        return vec![];
    }
    model
        .iter()
        .filter(|(key, _)| lower.is_none_or(|bound| key.as_slice() >= bound))
        .filter(|(key, _)| upper.is_none_or(|bound| key.as_slice() <= bound))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

#[test]
fn range_bounds_match_independent_map_over_multiple_tree_shapes() {
    for mode in 0..3 {
        let mut keys: Vec<Vec<u8>> = (0..100).map(|i| format!("key/{i:03}").into_bytes()).collect();
        if mode == 1 {
            keys.reverse();
        } else if mode == 2 {
            let mut state = 0xC0FFEE_u32;
            for i in (1..keys.len()).rev() {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                keys.swap(i, state as usize % (i + 1));
            }
        }
        let mut tree = BTree::new(3).unwrap();
        let mut model = BTreeMap::new();
        for (i, key) in keys.into_iter().enumerate() {
            let value = vec![i as u8; i % 9];
            tree.insert(key.clone(), value.clone());
            model.insert(key, value);
        }
        let queries: Vec<(Option<Vec<u8>>, Option<Vec<u8>>)> = vec![
            (None, None),
            (Some(b"key/020".to_vec()), None),
            (None, Some(b"key/030".to_vec())),
            (Some(b"key/020".to_vec()), Some(b"key/030".to_vec())),
            (Some(b"key/020x".to_vec()), Some(b"key/030".to_vec())),
            (Some(b"missing".to_vec()), Some(b"missing".to_vec())),
            (Some(b"key/050".to_vec()), Some(b"key/050".to_vec())),
            (Some(b"key/080".to_vec()), Some(b"key/010".to_vec())),
            (Some(vec![0]), Some(vec![1])),
        ];
        for (lower, upper) in queries {
            assert_eq!(
                tree.range(lower.as_deref(), upper.as_deref()),
                expected_range(&model, lower.as_deref(), upper.as_deref())
            );
        }
    }
}
