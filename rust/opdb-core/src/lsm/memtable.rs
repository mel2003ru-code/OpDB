//! LSM memtable (L02): a sorted in-memory map with tombstones. No files.
//! `None` as a value is a tombstone. Keys are compared bytewise.

use crate::Op;
use std::collections::BTreeMap;

const ENTRY_OVERHEAD: usize = 16;

#[derive(Debug, Default, Clone)]
pub struct Memtable {
    map: BTreeMap<Vec<u8>, Option<Vec<u8>>>,
    bytes: usize,
}

fn cost(key: &[u8], value: &Option<Vec<u8>>) -> usize {
    key.len() + value.as_ref().map_or(0, |v| v.len()) + ENTRY_OVERHEAD
}

impl Memtable {
    pub fn new() -> Memtable {
        Memtable::default()
    }

    fn set(&mut self, key: &[u8], value: Option<Vec<u8>>) {
        let added = cost(key, &value);
        if let Some(old) = self.map.insert(key.to_vec(), value) {
            self.bytes -= cost(key, &old);
        }
        self.bytes += added;
    }

    pub fn put(&mut self, key: &[u8], value: &[u8]) {
        self.set(key, Some(value.to_vec()));
    }

    /// Stores a tombstone, also for a key this memtable has not seen.
    pub fn delete(&mut self, key: &[u8]) {
        self.set(key, None);
    }

    /// Applies the operations in order.
    ///
    /// Empty and single-operation batches keep the direct path (no rebuild).
    /// Larger batches are collapsed into one ordered view (last operation per
    /// key wins) and merged into the map in a single pass, so the cost is one
    /// traversal of the key space rather than one lookup per operation.
    pub fn apply(&mut self, ops: &[Op]) {
        match ops {
            [] => {}
            [op] => match op {
                Op::Put(k, v) => self.put(k, v),
                Op::Delete(k) => self.delete(k),
            },
            _ => self.apply_batch(ops),
        }
    }

    fn apply_batch(&mut self, ops: &[Op]) {
        // One ordered view of the batch: last operation for a key wins.
        let mut batch: BTreeMap<&[u8], Option<&[u8]>> = BTreeMap::new();
        for op in ops {
            match op {
                Op::Put(k, v) => {
                    batch.insert(k.as_slice(), Some(v.as_slice()));
                }
                Op::Delete(k) => {
                    batch.insert(k.as_slice(), None);
                }
            }
        }
        // Single merge pass over the existing map and the batch.
        let mut merged: BTreeMap<Vec<u8>, Option<Vec<u8>>> = BTreeMap::new();
        let mut existing = self.map.iter().peekable();
        let mut incoming = batch.into_iter().peekable();
        loop {
            match (existing.peek(), incoming.peek()) {
                (Some((ek, _)), Some((ik, _))) => {
                    if ek.as_slice() < *ik {
                        let (k, v) = existing.next().expect("peeked entry");
                        merged.insert(k.clone(), v.clone());
                    } else if *ik < ek.as_slice() {
                        let (k, v) = incoming.next().expect("peeked entry");
                        merged.insert(k.to_vec(), v.map(|v| v.to_vec()));
                    } else {
                        existing.next();
                        let (k, v) = incoming.next().expect("peeked entry");
                        merged.insert(k.to_vec(), v.map(|v| v.to_vec()));
                    }
                }
                (Some(_), None) => {
                    let (k, v) = existing.next().expect("peeked entry");
                    merged.insert(k.clone(), v.clone());
                }
                (None, Some(_)) => {
                    let (k, v) = incoming.next().expect("peeked entry");
                    merged.insert(k.to_vec(), v.map(|v| v.to_vec()));
                }
                (None, None) => break,
            }
        }
        let mut bytes = 0usize;
        for (k, v) in &merged {
            bytes += cost(k, v);
        }
        self.map = merged;
        self.bytes = bytes;
    }

    /// `None`: unknown here. `Some(None)`: tombstone. `Some(Some(v))`: value.
    pub fn get(&self, key: &[u8]) -> Option<Option<&[u8]>> {
        self.map.get(key).map(|v| v.as_deref())
    }

    /// All entries in key order, tombstones included.
    pub fn iter(&self) -> impl Iterator<Item = (&[u8], Option<&[u8]>)> + '_ {
        self.map.iter().map(|(k, v)| (k.as_slice(), v.as_deref()))
    }

    /// Entries whose key starts with `prefix`, in key order, tombstones included.
    /// Starts at the inclusive lower bound `prefix` and stops at the first key
    /// outside the prefix, so unrelated keys are never visited.
    pub(crate) fn prefix_iter<'a>(
        &'a self,
        prefix: &'a [u8],
    ) -> impl Iterator<Item = (&'a [u8], Option<&'a [u8]>)> + 'a {
        self.map
            .range::<[u8], _>((std::ops::Bound::Included(prefix), std::ops::Bound::Unbounded))
            .take_while(move |(k, _)| k.starts_with(prefix))
            .map(|(k, v)| (k.as_slice(), v.as_deref()))
    }

    /// Number of entries, tombstones included.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Sum over entries of key length + value length (0 for a tombstone) + 16.
    pub fn approx_bytes(&self) -> usize {
        self.bytes
    }
}
