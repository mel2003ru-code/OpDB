//! LSM compaction (L10): size-tiered, all tables merged into one.

use super::sstable::SsTable;
use crate::Result;

/// Merges `tables` (ordered oldest to newest): newest wins; tombstones are dropped because nothing older remains.
///
/// Single-pass k-way merge: one sorted stream per table, so memory is O(tables)
/// cursors plus the output vector rather than O(distinct keys).
pub fn merge_tables(tables: &[&SsTable]) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
    let mut streams: Vec<std::vec::IntoIter<(Vec<u8>, Option<Vec<u8>>)>> = Vec::with_capacity(tables.len());
    for table in tables {
        streams.push(table.iter_all()?.into_iter());
    }
    let mut out: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    loop {
        // Smallest key still pending in any stream.
        let mut min_key: Option<&[u8]> = None;
        for stream in &streams {
            if let Some((k, _)) = stream.as_slice().first() {
                if min_key.map_or(true, |m| k.as_slice() < m) {
                    min_key = Some(k.as_slice());
                }
            }
        }
        let Some(key) = min_key else { break; };
        let key = key.to_vec();
        // Newest table wins: scan newest to oldest, first hit decides.
        let mut value: Option<Option<Vec<u8>>> = None;
        for stream in streams.iter_mut().rev() {
            if stream.as_slice().first().is_some_and(|(k, _)| *k == key) {
                value = Some(stream.next().expect("peeked entry").1);
                break;
            }
        }
        // Drop the same key from every older stream.
        for stream in streams.iter_mut() {
            if stream.as_slice().first().is_some_and(|(k, _)| *k == key) {
                stream.next();
            }
        }
        if let Some(Some(v)) = value {
            out.push((key, v));
        }
    }
    Ok(out)
}
