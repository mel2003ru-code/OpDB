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
    /// The batch is collapsed to the last operation per key before touching
    /// the map, so a batch of N ops over K distinct keys performs at most K
    /// map mutations while keeping the per-op result (later ops win).
    pub fn apply(&mut self, ops: &[Op]) {
        if ops.is_empty() {
            return;
        }
        // Last op per key: later ops overwrite earlier ones for the same key.
        let mut last: BTreeMap<&[u8], Option<&[u8]>> = BTreeMap::new();
        for op in ops {
            match op {
                Op::Put(k, v) => {
                    last.insert(k.as_slice(), Some(v.as_slice()));
                }
                Op::Delete(k) => {
                    last.insert(k.as_slice(), None);
                }
            }
        }
        for (key, value) in last {
            self.set(key, value.map(|v| v.to_vec()));
        }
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
