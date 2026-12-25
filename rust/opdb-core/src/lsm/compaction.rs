//! LSM compaction (L10): size-tiered, all tables merged into one.

use super::sstable::{SsTable, TableCursor};
use crate::Result;

/// Merges `tables` (ordered oldest to newest): newest wins; tombstones are dropped because nothing older remains.
///
/// Cursor-based k-way merge: each table advances one decoded block at a time,
/// so memory is one block per table plus the output vector rather than a
/// materialized copy of every input table.
pub fn merge_tables(tables: &[&SsTable]) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
    let mut cursors: Vec<TableCursor<'_>> = Vec::with_capacity(tables.len());
    for table in tables {
        cursors.push(table.cursor());
    }
    let mut out: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    loop {
        // Smallest key still pending in any stream.
        let mut min_key: Option<Vec<u8>> = None;
        for cursor in cursors.iter_mut() {
            if let Some((key, _)) = cursor.peek()? {
                if min_key.as_deref().map_or(true, |m| key.as_slice() < m) {
                    min_key = Some(key.clone());
                }
            }
        }
        let Some(key) = min_key else { break; };
        // Newest table wins: scan newest to oldest, first hit decides.
        let mut value: Option<Option<Vec<u8>>> = None;
        for cursor in cursors.iter_mut().rev() {
            if cursor.peek()?.is_some_and(|(k, _)| k.as_slice() == key.as_slice()) {
                value = cursor.next_entry()?.map(|(_, v)| v);
                break;
            }
        }
        // Drop the same key from every older stream (the winner already advanced).
        for cursor in cursors.iter_mut() {
            if cursor.peek()?.is_some_and(|(k, _)| k.as_slice() == key.as_slice()) {
                let _ = cursor.next_entry()?;
            }
        }
        if let Some(Some(v)) = value {
            out.push((key, v));
        }
    }
    for cursor in &mut cursors {
        cursor.finish()?;
    }
    Ok(out)
}
