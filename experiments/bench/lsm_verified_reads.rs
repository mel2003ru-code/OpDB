//! Compile the same workload against each release rlib, add --cfg new_reader
//! for the candidate. Arguments: generated "key hexvalue" file, byte budget.
use opdb_core::{lsm::{db::Db, SyncPolicy}, Op};
use std::{collections::BTreeMap, fs, time::Instant};

type Model = BTreeMap<Vec<u8>, Vec<u8>>;

fn next(seed: &mut u64, n: usize) -> usize {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    (*seed >> 33) as usize % n
}

fn verify(db: &Db, model: &Model) {
    let rows = db.scan_limit(b"", usize::MAX).unwrap();
    assert_eq!(rows.len(), model.len());
    assert!(rows.iter().zip(model).all(|((k,v),(x,y))| k == x && v == y));
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let budget: usize = args[2].parse().unwrap();
    #[cfg(not(new_reader))]
    assert_eq!(budget, 0);
    let rows: Vec<_> = fs::read_to_string(&args[1]).unwrap().lines().map(|line| {
        let (key, hex) = line.split_once(' ').unwrap();
        let value: Vec<_> = (0..hex.len()).step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i+2], 16).unwrap()).collect();
        (key.as_bytes().to_vec(), value)
    }).collect();
    let n = rows.len();
    let mut model: Model = rows.iter().cloned().collect();
    assert_eq!(model.len(), n);
    assert_eq!(n, 100_000);
    assert!(rows.iter().all(|(_, v)| v.len() == rows[0].1.len()));
    let mut seed = 0x9E3779B97F4A7C15;
    let mut keys = |size| (0..2000).map(|_| rows[next(&mut seed, size)].0.clone()).collect::<Vec<_>>();
    let random = keys(n);
    let hot = keys(32);
    let missing: Vec<_> = random[..500].iter().map(|k| [k.as_slice(), b"~"].concat()).collect();
    let dir = std::env::temp_dir().join(format!("opdb-verified-run-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let open = || {
        let mut db = Db::open(&dir, SyncPolicy::EveryBatch).unwrap();
        db.set_compaction_trigger(Some(4));
        #[cfg(new_reader)]
        if budget > 0 { db.configure_block_cache(budget).unwrap(); }
        db
    };
    let mut db = open();
    let mut bytes = 0;
    let start = Instant::now();
    for batch in rows.chunks(1000) {
        let ops: Vec<_> = batch.iter().map(|(k,v)| Op::Put(k.clone(), v.clone())).collect();
        db.write_batch(&ops).unwrap();
        bytes += batch.iter().map(|(k,v)| k.len() + v.len() + 16).sum::<usize>();
        if bytes >= 4 * 1024 * 1024 {
            db.flush().unwrap();
            bytes = 0;
        }
    }
    println!("insert {}", start.elapsed().as_nanos());
    db.close().unwrap();
    drop(db);
    let mut db = open();
    verify(&db, &model);
    let read = |db: &Db, name: &str, probes: &[Vec<u8>]| {
        #[cfg(new_reader)]
        let (h0, m0, _) = db.block_cache_stats();
        let start = Instant::now();
        let got: Vec<_> = probes.iter().map(|k| db.try_get(k).unwrap()).collect();
        println!("{name} {}", start.elapsed().as_nanos());
        #[cfg(new_reader)]
        {
            let (h, m, used) = db.block_cache_stats();
            assert!(used <= budget);
            println!("{name}_hits {}\n{name}_misses {}", h-h0, m-m0);
        }
        for (k,v) in probes.iter().zip(got) { assert_eq!(v.as_ref(), model.get(k)); }
    };
    read(&db, "reopened", &random);
    db.flush().unwrap();
    db.compact().unwrap();
    assert_eq!(db.table_count(), 1);
    db.close().unwrap();
    drop(db);
    let mut db = open();
    verify(&db, &model);
    read(&db, "random", &random);
    read(&db, "hot", &hot);
    read(&db, "missing", &missing);
    let start = Instant::now();
    let groups: Vec<_> = (0..100).map(|i| {
        let prefix = format!("grp{}/", (i * 683) % 1000).into_bytes();
        let result = db.scan_limit(&prefix, usize::MAX).unwrap();
        (prefix, result)
    }).collect();
    println!("prefix {}", start.elapsed().as_nanos());
    for (p, result) in groups {
        assert_eq!(result.len(), 100);
        assert!(result.iter().map(|(k,v)| (k,v)).eq(model.range(p.clone()..)
            .take_while(|(k,_)| k.starts_with(&p))));
    }
    verify(&db, &model);
    let mut updates = Vec::new();
    let mut deletes = Vec::new();
    for i in 0..1000 {
        let (k, mut v) = rows[i * 97].clone();
        v[0] ^= 165;
        model.insert(k.clone(), v.clone());
        updates.push(Op::Put(k,v));
        deletes.push(Op::Delete(rows[n - 1 - i * 97].0.clone()));
    }
    db.write_batch(&updates).unwrap();
    verify(&db, &model);
    for op in &deletes {
        if let Op::Delete(k) = op { assert!(model.remove(k).is_some()); }
    }
    db.write_batch(&deletes).unwrap();
    verify(&db, &model);
    for (name, every) in [("mix95", 20), ("mix50", 2)] {
        let mut seed = 257;
        let mut expected = Vec::new();
        let seq: Vec<_> = (0..200).map(|i| {
            let (k, mut v) = rows[next(&mut seed, 2800)].clone();
            if i % every == every - 1 {
                v[0] ^= i as u8;
                model.insert(k.clone(), v.clone());
            } else {
                expected.push(model.get(&k).cloned());
            }
            (k,v)
        }).collect();
        let mut got = Vec::new();
        let start = Instant::now();
        for (i,(k,v)) in seq.iter().enumerate() {
            if i % every == every - 1 { db.put(k, v).unwrap(); }
            else { got.push(db.try_get(k).unwrap()); }
        }
        println!("{name} {}", start.elapsed().as_nanos());
        assert_eq!(got, expected);
        verify(&db, &model);
    }
    #[cfg(new_reader)]
    {
        let (hits, misses, charged) = db.block_cache_stats();
        assert!(charged <= budget);
        println!("hits {hits}\nmisses {misses}\ncharged {charged}");
    }
    db.close().unwrap();
    drop(db);
    let db = open();
    verify(&db, &model);
    drop(db);
    fs::remove_dir_all(dir).unwrap();
}
