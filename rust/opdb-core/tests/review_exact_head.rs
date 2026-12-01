//! R10 split-range SUM over the native ordered index.
use opdb_core::btree::BTree;

const SEED: u64 = 324198;
const QUERIES: usize = 401;
const TENANTS: u16 = 1;
const SHA: &str = "c1e3540456b29a37eee37b4a68ca5226f46853e6";
const INJECT_MODEL_FAULT: bool = false;

fn draw(state: &mut u64, limit: u16) -> u16 {
    *state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
    ((*state >> 32) % u64::from(limit)) as u16
}

fn key(tenant: u16, bucket: u16, row: u16) -> Vec<u8> {
    [tenant, bucket, row].iter().flat_map(|v| v.to_be_bytes()).collect()
}

fn sum(tree: &BTree, tenant: u16, lo: u16, hi: u16) -> i64 {
    tree.range(Some(&key(tenant, lo, 0)), Some(&key(tenant, hi, u16::MAX)))
        .into_iter().map(|(_, v)| i64::from_be_bytes(v.try_into().unwrap())).sum()
}

fn probe(mut seed: u64, queries: usize, fault: bool) -> Result<(), usize> {
    let mut tree = BTree::new(4).unwrap();
    let mut rows = Vec::new();
    for row in 0..400 {
        let tenant = draw(&mut seed, TENANTS);
        let bucket = draw(&mut seed, 128);
        let value = i64::from(draw(&mut seed, 2001)) - 1000;
        rows.push((tenant, bucket, value));
        tree.insert(key(tenant, bucket, row), value.to_be_bytes().to_vec());
    }
    for query in 0..queries {
        let tenant = draw(&mut seed, TENANTS);
        let lo = draw(&mut seed, 128);
        let hi = lo + draw(&mut seed, 128 - lo);
        let mid = lo + draw(&mut seed, hi - lo + 1);
        let whole = sum(&tree, tenant, lo, hi);
        let parts = sum(&tree, tenant, lo, mid) + sum(&tree, tenant, mid + 1, hi);
        let expected: i64 = rows.iter().filter(|(t,b,_)| *t == tenant && (lo..=hi).contains(b))
            .map(|(_,_,v)| *v).sum();
        if whole != parts || whole != expected + i64::from(fault && query == 0) {
            return Err(query);
        }
    }
    Ok(())
}

#[test]
fn research_r_rust_12() {
    probe(SEED, QUERIES, INJECT_MODEL_FAULT).expect("split or row oracle mismatch");
    println!(r#"{{"hypothesis":"R-RUST-12","engine":"rust_btree","result":"PASS","seed":{},"commit":"{}","config":{{"rows":400,"queries":{},"tenants":{}}},"evidence":{{"assertions":{}}},"limits":"in-memory integer range sums"}}"#, SEED, SHA, QUERIES, TENANTS, QUERIES * 2);
}

#[test]
fn perturbed_row_oracle_is_rejected() {
    assert_eq!(probe(17, 1, true), Err(0));
}

#[test]
fn duplicate_buckets_and_empty_halves() {
    let mut tree = BTree::new(2).unwrap();
    for (tenant,bucket,row,value) in [(0,127,0,-13_i64),(0,127,1,7),(1,127,0,50)] {
        tree.insert(key(tenant,bucket,row), value.to_be_bytes().to_vec());
    }
    assert_eq!(sum(&tree,0,127,127), -6);
    assert_eq!(sum(&tree,0,128,127), 0);
    assert_eq!(sum(&tree,0,0,126), 0);
}
