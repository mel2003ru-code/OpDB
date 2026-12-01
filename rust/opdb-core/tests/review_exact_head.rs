use opdb_core::btree::BTree;
use std::collections::BTreeMap;

fn oracle_range(
    model: &BTreeMap<Vec<u8>, Vec<u8>>,
    lower: Option<&[u8]>,
    upper: Option<&[u8]>,
) -> Vec<(Vec<u8>, Vec<u8>)> {
    if matches!((lower, upper), (Some(low), Some(high)) if low > high) {
        return vec![];
    }
    model.iter()
        .filter(|(key, _)| lower.is_none_or(|bound| key.as_slice() >= bound))
        .filter(|(key, _)| upper.is_none_or(|bound| key.as_slice() <= bound))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

#[test]
fn degree_seven_binary_range_boundaries_match_oracle() {
    let mut keys = vec![vec![], vec![0], vec![255; 1024]];
    for i in 0..700u32 {
        let mut key = Vec::new();
        key.extend_from_slice(&((i * 19) % 131).to_be_bytes());
        key.extend(std::iter::repeat((i % 251) as u8).take((i % 37 + 1) as usize));
        keys.push(key);
    }
    let mut state = 0xA11CE_u32;
    for i in (1..keys.len()).rev() {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        keys.swap(i, state as usize % (i + 1));
    }
    let mut tree = BTree::new(7).unwrap();
    let mut model = BTreeMap::new();
    for (i, key) in keys.into_iter().enumerate() {
        let value = vec![(i * 13) as u8; i % 23];
        tree.insert(key.clone(), value.clone());
        model.insert(key, value);
    }
    let ordered: Vec<_> = model.keys().cloned().collect();
    let mut queries = vec![
        (None, None),
        (Some(vec![0]), None),
        (None, Some(vec![255; 1024])),
        (Some(vec![9, 0]), Some(vec![9, 0])),
        (Some(vec![255; 1024]), Some(vec![0])),
        (Some(vec![250, 1, 2]), Some(vec![250, 1, 3])),
    ];
    for start in (0..ordered.len()).step_by(17) {
        let end = (start + 29).min(ordered.len() - 1);
        queries.push((Some(ordered[start].clone()), Some(ordered[end].clone())));
        queries.push((Some(ordered[end].clone()), Some(ordered[start].clone())));
    }
    for (lower, upper) in queries {
        assert_eq!(tree.range(lower.as_deref(), upper.as_deref()), oracle_range(&model, lower.as_deref(), upper.as_deref()));
    }
}
