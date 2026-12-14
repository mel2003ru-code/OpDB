#![cfg(unix)]
use opdb_core::btree_disk::CachePolicy;
use opdb_core::btree_manifest::CommitBoundary;
use opdb_core::btree_persistent::{Mutation::{Delete, Put}, PersistentBTree, PersistentError};
use std::{collections::BTreeMap, fs, io, path::PathBuf, time::{SystemTime, UNIX_EPOCH}};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

type Model = BTreeMap<Vec<u8>, Vec<u8>>;

fn check(tree: &mut PersistentBTree, model: &Model) {
    assert_eq!(tree.batch(&[]).unwrap(), model.len());
    assert_eq!(tree.entries().unwrap(), model.clone().into_iter().collect::<Vec<_>>());
}

#[test]
fn committed_counts_and_path_reads() {
    for seed in [9201u32, 9257, 9299] {
        for slots in [0, 6] {
            let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            let dir = Temp(std::env::temp_dir().join(format!("count-{}-{stamp}-{seed}-{slots}", std::process::id())));
            fs::create_dir(&dir.0).unwrap();
            let p = dir.0.join("pages");
            let m = dir.0.join("manifest");
            let mut t = PersistentBTree::create(&p, &m).unwrap();
            let mut model = Model::new();
            check(&mut t, &model);
            let key = |i: u32| (seed ^ i.wrapping_mul(2654435761)).to_be_bytes().to_vec();
            for i in 0..192 {
                model.insert(key(i), vec![i as u8; 80]);
            }
            let ops: Vec<_> = model.iter().map(|(k,v)| Put(k.clone(), v.clone())).collect();
            assert_eq!(t.batch(&ops).unwrap(), model.len());
            assert!(fs::metadata(&p).unwrap().len() > 8 * 4096);
            check(&mut t, &model);
            assert_eq!(t.put(vec![], vec![255]).unwrap(), model.insert(vec![], vec![255]));
            check(&mut t, &model);
            assert_eq!(t.delete(&key(191)).unwrap(), model.remove(&key(191)));
            check(&mut t, &model);
            let binary = vec![0,255,0];
            let ops = [Delete(vec![]), Put(binary.clone(), vec![1]), Delete(binary.clone()),
                       Put(binary.clone(), vec![]), Delete(key(190))];
            model.remove(&vec![]);
            model.remove(&key(190));
            model.insert(binary, vec![]);
            assert_eq!(t.batch(&ops).unwrap(), model.len());
            check(&mut t, &model);
            drop(t);
            let mut t = PersistentBTree::open(&p, &m).unwrap();
            check(&mut t, &model);
            let budget = slots * t.page_cache_stats().slot_bytes;
            t.configure_page_cache(CachePolicy::Lru, budget).unwrap();
            let mut totals = (0, 0);
            for i in 0..16 {
                let k = key((seed + 37*i) % 190);
                let v = vec![255-i as u8; 80];
                let before = t.page_cache_stats().page_file_reads;
                assert_eq!(t.get(&k).unwrap().as_ref(), model.get(&k));
                let warm = t.page_cache_stats().page_file_reads;
                assert!(model.insert(k.clone(), v.clone()).is_some());
                assert_eq!(t.batch(&[Put(k, v)]).unwrap(), model.len());
                let after = t.page_cache_stats().page_file_reads;
                assert_eq!(t.entries().unwrap(), model.clone().into_iter().collect::<Vec<_>>());
                let path = after - warm;
                let full = t.page_cache_stats().page_file_reads - after;
                assert!(path < full, "seed={seed} slots={slots} path={path} full={full}");
                assert_eq!(path, if slots == 0 { warm - before } else { 0 });
                totals.0 += path;
                totals.1 += full;
            }
            println!("seed={seed} slots={slots} replacements=16 path={} full={}", totals.0, totals.1);
            let generation = t.generation();
            assert!(matches!(t.put(key(400), vec![1;8192]), Err(PersistentError::RecordTooLarge)));
            assert_eq!(t.generation(), generation);
            check(&mut t, &model);
            let result = t.batch_with_hook(&[Delete(key(1))], |step| {
                if step == CommitBoundary::TempSynced {
                    Err(io::Error::other("before rename"))
                } else {
                    Ok(())
                }
            });
            assert!(result.is_err());
            assert!(matches!(t.batch(&[]), Err(PersistentError::Poisoned)));
            drop(t);
            let mut reopened = PersistentBTree::open(&p, &m).unwrap();
            assert_eq!(reopened.generation(), generation);
            check(&mut reopened, &model);
        }
    }
}

#[test]
fn failed_replacement_preserves_last_acknowledged_version() {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = Temp(std::env::temp_dir().join(format!("replace-{}-{stamp}", std::process::id())));
    fs::create_dir(&dir.0).unwrap();
    let p = dir.0.join("pages");
    let m = dir.0.join("manifest");
    let mut tree = PersistentBTree::create(&p, &m).unwrap();
    let mut expected = Model::new();
    for i in 0..73u8 {
        expected.insert(vec![i, 0], vec![i; 32]);
    }
    let initial: Vec<_> = expected.iter().map(|(k, v)| Put(k.clone(), v.clone())).collect();
    assert_eq!(tree.batch(&initial).unwrap(), expected.len());
    let key = vec![37, 0];
    assert_eq!(tree.put(key.clone(), vec![3; 32]).unwrap(), expected.insert(key.clone(), vec![3; 32]));
    check(&mut tree, &expected);
    let generation = tree.generation();
    let mut injected = false;
    let failed = tree.batch_with_hook(&[Put(key, vec![7; 32])], |step| {
        if step == CommitBoundary::TempSynced {
            injected = true;
            return Err(io::Error::other("reject replacement before rename"));
        }
        Ok(())
    });
    assert!(injected && failed.is_err());
    assert!(matches!(tree.batch(&[]), Err(PersistentError::Poisoned)));
    drop(tree);
    let mut reopened = PersistentBTree::open(&p, &m).unwrap();
    assert_eq!(reopened.generation(), generation);
    check(&mut reopened, &expected);
}

#[test]
fn reopen_rejects_future_child_even_with_valid_checksum() {
    use opdb_core::btree_disk::{decode, encode, PAGE_SIZE};
    use opdb_core::btree_manifest::{decode_manifest, ManifestError};

    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = Temp(std::env::temp_dir().join(format!("future-{}-{stamp}", std::process::id())));
    fs::create_dir(&dir.0).unwrap();
    let p = dir.0.join("pages");
    let m = dir.0.join("manifest");
    let mut tree = PersistentBTree::create(&p, &m).unwrap();
    let ops: Vec<_> = (0..96u8).map(|i| Put(vec![i], vec![i; 64])).collect();
    assert_eq!(tree.batch(&ops).unwrap(), ops.len());
    drop(tree);

    let manifest = decode_manifest(&fs::read(&m).unwrap()).unwrap();
    let mut bytes = fs::read(&p).unwrap();
    let root = bytes.chunks_exact(PAGE_SIZE).map(|b| decode(b).unwrap())
        .find(|page| page.id == manifest.root_id).unwrap();
    let child_id = root.children[0];
    let slot = bytes.chunks_exact_mut(PAGE_SIZE)
        .find(|b| decode(b).unwrap().id == child_id).unwrap();
    let mut child = decode(slot).unwrap();
    child.generation = manifest.generation + 1;
    slot.copy_from_slice(&encode(&child).unwrap());
    assert_eq!(decode(slot).unwrap().generation, child.generation);
    fs::write(&p, bytes).unwrap();
    assert!(matches!(PersistentBTree::open(&p, &m),
        Err(PersistentError::Storage(ManifestError::InvalidGraph { page_id, .. }))
            if page_id == child_id));
}
