//! LSM compaction (L10): size-tiered, all tables merged into one.

use super::sstable::SsTable;
use crate::Result;
use std::collections::BTreeMap;

/// Merges `tables` (ordered oldest to newest): newest wins; tombstones are dropped because nothing older remains.
pub fn merge_tables(tables: &[&SsTable]) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
    let mut merged: BTreeMap<Vec<u8>, Option<Vec<u8>>> = BTreeMap::new();
    for table in tables {
        for (k, v) in table.iter_all()? {
            merged.insert(k, v);
        }
    }
    Ok(merged.into_iter().filter_map(|(k, v)| v.map(|v| (k, v))).collect())
}
