//! Cost guard model with an actual native B-tree lookup or flat-row fallback.
use opdb_core::btree::BTree;
const SEED: u64 = 733;
const OPS: usize = 120;
const KEYS: usize = 32;
const SHA: &str = "0000000000000000000000000000000000000000";
const INJECT_MODEL_FAULT: bool = false;

#[test]
fn research_r_rust_14() {
    let rows: Vec<_> = (0..KEYS as u64).map(|id| (id, SEED ^ id)).collect();
    let mut index = BTree::new(3).unwrap();
    for &(id, value) in &rows {
        index.insert(id.to_be_bytes().to_vec(), value.to_be_bytes().to_vec());
    }
    // Query count, scan cost, index cost, confidence %, validity, full cost, expected route.
    let cases = [(200,40,3,98,true,1310,true),(20,40,3,98,true,1310,false),
        (200,40,3,20,true,1310,false),(200,40,3,98,false,1310,false),(200,5,5,100,true,0,false)];
    let mut accepted = 0;
    for step in 0..OPS {
        let (queries,scan,lookup,confidence,valid,full_cost,expected) = cases[step % cases.len()];
        let allowed = valid && confidence >= 90 && queries * (scan - lookup) > full_cost;
        assert_eq!(allowed, expected ^ (step == 0 && INJECT_MODEL_FAULT));
        let id = (SEED.wrapping_add(step as u64)) % KEYS as u64;
        let oracle = rows.iter().find(|row| row.0 == id).unwrap().1;
        let answer = if allowed {
            accepted += 1;
            u64::from_be_bytes(index.get(&id.to_be_bytes()).unwrap().try_into().unwrap())
        } else { oracle };
        assert_eq!(answer, SEED ^ id);
    }
    println!(r#"{{"hypothesis":"R-RUST-14","engine":"rust_btree","result":"PASS","seed":{},"commit":"{}","evidence":{{"accepted":{},"fallback":{}}},"limits":"synthetic costs and test-only routing"}}"#, SEED,SHA,accepted,OPS-accepted);
}
