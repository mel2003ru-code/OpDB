//! Validate the entire published B-tree graph before admitting a reopened
//! root. A damaged or missing committed page is never silently discarded.
//! Orphan pages are not traversed; PageStore::open still validates their
//! encoded bytes conservatively before constructing its ID map.

use crate::btree_disk::PageStore;
use crate::btree_manifest::{ManifestError, RootManifest};
use std::collections::HashSet;

/// Returns the number of unique pages reachable from the published root.
/// Enforces tree topology, page generations and strict separator ranges.
/// This deliberately does not implement B-tree operations or repair pages.
pub fn verify_reachable(
    pages: &mut PageStore,
    manifest: RootManifest,
) -> Result<usize, ManifestError> {
    verify_reachable_with_rows(pages, manifest).map(|(page_count, _)| page_count)
}

/// Same validation as `verify_reachable`, additionally returning the number of
/// stored records (internal separators included) seen during that single
/// traversal. The page-count semantics are unchanged.
pub fn verify_reachable_with_rows(
    pages: &mut PageStore,
    manifest: RootManifest,
) -> Result<(usize, usize), ManifestError> {
    let mut seen = HashSet::new();
    let mut rows = 0usize;
    let mut leaf_depth = None::<usize>;
    let mut pending = vec![(manifest.root_id, None::<Vec<u8>>, None::<Vec<u8>>, 0usize)];
    while let Some((id, lower, upper, depth)) = pending.pop() {
        if !seen.insert(id) {
            return Err(ManifestError::InvalidGraph {
                page_id: id, reason: "cycle or shared child",
            });
        }
        let page = pages.read_page(id)?;
        if page.generation > manifest.generation
            || (id == manifest.root_id && page.generation != manifest.generation)
        {
            return Err(ManifestError::InvalidGraph {
                page_id: id, reason: "generation newer than published root",
            });
        }
        rows += page.entries.len();
        for (key, _) in &page.entries {
            if lower.as_ref().is_some_and(|lo| key <= lo)
                || upper.as_ref().is_some_and(|hi| key >= hi)
            {
                return Err(ManifestError::InvalidGraph {
                    page_id: id, reason: "key outside parent separators",
                });
            }
        }
        if page.children.is_empty() {
            if depth > 0 && page.entries.is_empty() {
                return Err(ManifestError::InvalidGraph {
                    page_id: id, reason: "empty non-root leaf",
                });
            }
            if let Some(expected) = leaf_depth {
                if depth != expected {
                    return Err(ManifestError::InvalidGraph {
                        page_id: id, reason: "unequal leaf depths",
                    });
                }
            } else {
                leaf_depth = Some(depth);
            }
        } else {
            for (i, &child) in page.children.iter().enumerate() {
                let lo = if i == 0 {
                    lower.clone()
                } else {
                    Some(page.entries[i - 1].0.clone())
                };
                let hi = if i == page.entries.len() {
                    upper.clone()
                } else {
                    Some(page.entries[i].0.clone())
                };
                pending.push((child, lo, hi, depth + 1));
            }
        }
    }
    Ok((seen.len(), rows))
}
