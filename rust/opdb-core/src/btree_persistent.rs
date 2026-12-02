//! Experimental persistent ordered B-tree operations over immutable COW pages.
//!
//! Correctness-first v0: each successful batch rebuilds a balanced page tree
//! from the prior committed key order. All new pages are appended; the atomic
//! manifest publishes only after durable page and directory sync. This is
//! deliberately O(n) per batch, not a read/write performance claim.
//! Unlike the model tests this implementation uses a sorted Vec, not BTreeMap.

use crate::btree_disk::{self, DiskPage};
use crate::btree_manifest::{CommitBoundary, ManifestError, RootPublisher};
use std::io;
use std::path::Path;

#[derive(Clone, Debug)]
pub enum Mutation {
    Put(Vec<u8>, Vec<u8>),
    Delete(Vec<u8>),
}

#[derive(Debug)]
pub enum PersistentError {
    Storage(ManifestError),
    RecordTooLarge,
    Poisoned,
}
impl From<ManifestError> for PersistentError {
    fn from(error: ManifestError) -> Self { Self::Storage(error) }
}
pub type Result<T> = std::result::Result<T, PersistentError>;

// A dry-run layout is validated by the actual 4096-byte page codec before
// any page IDs are reserved or bytes are appended to a persistent file.
enum PageLayout {
    Leaf,
    Branch(Vec<(usize, PageLayout)>),
}

pub struct PersistentBTree {
    publisher: RootPublisher,
    poisoned: bool,
}

impl PersistentBTree {
    pub fn create(page_path: impl AsRef<Path>, manifest_path: impl AsRef<Path>) -> Result<Self> {
        let mut publisher = RootPublisher::create(page_path, manifest_path)?;
        let id = publisher.allocate_page_id()?;
        publisher.publish(&[DiskPage {
            id, generation: 1, entries: Vec::new(), children: Vec::new(),
        }], id)?;
        Ok(Self { publisher, poisoned: false })
    }

    pub fn open(page_path: impl AsRef<Path>, manifest_path: impl AsRef<Path>) -> Result<Self> {
        Ok(Self {
            publisher: RootPublisher::open(page_path, manifest_path)?,
            poisoned: false,
        })
    }

    pub fn generation(&self) -> u64 {
        self.publisher.root().expect("published root").generation
    }

    fn ensure_healthy(&self) -> Result<()> {
        if self.poisoned { Err(PersistentError::Poisoned) } else { Ok(()) }
    }

    fn read_page(&mut self, id: u64) -> Result<DiskPage> {
        self.ensure_healthy()?;
        match self.publisher.read_page(id) {
            Ok(page) => Ok(page),
            Err(error) => {
                self.poisoned = true;
                Err(PersistentError::Storage(error))
            }
        }
    }

    pub fn get(&mut self, key: &[u8]) -> Result<Option<Vec<u8>>> {
        self.ensure_healthy()?;
        let mut id = self.publisher.root().expect("published root").root_id;
        loop {
            let page = self.read_page(id)?;
            match page.entries.binary_search_by(|(k, _)| k.as_slice().cmp(key)) {
                Ok(i) => return Ok(Some(page.entries[i].1.clone())),
                Err(_) if page.children.is_empty() => return Ok(None),
                Err(i) => id = page.children[i],
            }
        }
    }

    fn walk(
        publisher: &mut RootPublisher, id: u64,
        out: &mut Vec<(Vec<u8>, Vec<u8>)>,
    ) -> std::result::Result<(), ManifestError> {
        let page = publisher.read_page(id)?;
        if page.children.is_empty() {
            out.extend(page.entries);
        } else {
            for (i, entry) in page.entries.into_iter().enumerate() {
                Self::walk(publisher, page.children[i], out)?;
                out.push(entry);
            }
            Self::walk(publisher, *page.children.last().unwrap(), out)?;
        }
        Ok(())
    }

    pub fn entries(&mut self) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        self.ensure_healthy()?;
        let root = self.publisher.root().expect("published root").root_id;
        let mut entries = Vec::new();
        if let Err(error) = Self::walk(&mut self.publisher, root, &mut entries) {
            self.poisoned = true;
            return Err(PersistentError::Storage(error));
        }
        Ok(entries)
    }

    // Range traversal: visit only children whose separator interval can
    // intersect [lower, upper]. The generic reader permits a deterministic
    // independent page-read-count test without modifying durable storage.
    fn walk_range<F>(
        read: &mut F,
        id: u64,
        lower: Option<&[u8]>,
        upper: Option<&[u8]>,
        out: &mut Vec<(Vec<u8>, Vec<u8>)>,
    ) -> std::result::Result<(), ManifestError>
    where F: FnMut(u64) -> std::result::Result<DiskPage, ManifestError>,
    {
        let page = read(id)?;
        if page.children.is_empty() {
            out.extend(page.entries.into_iter().filter(|(k, _)| {
                lower.is_none_or(|bound| k.as_slice() >= bound)
                    && upper.is_none_or(|bound| k.as_slice() <= bound)
            }));
            return Ok(());
        }
        for (i, (key, value)) in page.entries.iter().enumerate() {
            let previous = i.checked_sub(1).map(|p| page.entries[p].0.as_slice());
            // Child i contains only keys strictly between neighboring
            // separators, so equality cannot belong to that subtree.
            let below_next = lower.is_none_or(|bound| bound < key.as_slice());
            let above_previous = upper.is_none_or(|bound| {
                previous.is_none_or(|previous_key| bound > previous_key)
            });
            if below_next && above_previous {
                Self::walk_range(read, page.children[i], lower, upper, out)?;
            }
            if lower.is_none_or(|bound| key.as_slice() >= bound)
                && upper.is_none_or(|bound| key.as_slice() <= bound)
            {
                out.push((key.clone(), value.clone()));
            }
            if upper.is_some_and(|bound| key.as_slice() > bound) {
                return Ok(());
            }
        }
        let last = &page.entries.last().expect("verified internal page has separator").0;
        if upper.is_none_or(|bound| bound > last.as_slice()) {
            Self::walk_range(
                read,
                *page.children.last().expect("verified internal page has last child"),
                lower, upper, out,
            )?;
        }
        Ok(())
    }

    /// Inclusive ordered byte-key range; prunes unrelated COW subtrees.
    pub fn range(
        &mut self, lower: Option<&[u8]>, upper: Option<&[u8]>,
    ) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        self.ensure_healthy()?;
        if matches!((lower, upper), (Some(a), Some(b)) if a > b) {
            return Ok(Vec::new());
        }
        let root = self.publisher.root().expect("published root").root_id;
        let mut out = Vec::new();
        let mut fetch = |id| self.publisher.read_page(id);
        if let Err(error) = Self::walk_range(&mut fetch, root, lower, upper, &mut out) {
            self.poisoned = true;
            return Err(PersistentError::Storage(error));
        }
        Ok(out)
    }

    pub fn put(&mut self, key: Vec<u8>, value: Vec<u8>) -> Result<Option<Vec<u8>>> {
        let old = self.get(&key)?;
        self.batch(&[Mutation::Put(key, value)])?;
        Ok(old)
    }

    pub fn delete(&mut self, key: &[u8]) -> Result<Option<Vec<u8>>> {
        let old = self.get(key)?;
        if old.is_some() {
            self.batch(&[Mutation::Delete(key.to_vec())])?;
        }
        Ok(old)
    }

    pub fn batch(&mut self, ops: &[Mutation]) -> Result<usize> {
        self.batch_with_hook(ops, |_| Ok(()))
    }

    /// The hook is solely for fault injection in tests; it runs after named
    /// syscall boundaries and must not be used to claim power-loss safety.
    pub fn batch_with_hook<F>(&mut self, ops: &[Mutation], hook: F) -> Result<usize>
    where F: FnMut(CommitBoundary) -> io::Result<()>
    {
        self.ensure_healthy()?;
        if ops.is_empty() { return Ok(self.entries()?.len()); }

        // Validate every incoming record before mutating any durable bytes.
        for op in ops {
            if let Mutation::Put(k, v) = op {
                let sample = DiskPage {
                    id: 1, generation: 1,
                    entries: vec![(k.clone(), v.clone())], children: vec![],
                };
                if btree_disk::encode(&sample).is_err() {
                    return Err(PersistentError::RecordTooLarge);
                }
            }
        }
        let mut entries = self.entries()?;
        for op in ops {
            match op {
                Mutation::Put(key, value) => {
                    match entries.binary_search_by(|(k, _)| k.cmp(key)) {
                        Ok(i) => entries[i].1 = value.clone(),
                        Err(i) => entries.insert(i, (key.clone(), value.clone())),
                    }
                }
                Mutation::Delete(key) => {
                    if let Ok(i) = entries.binary_search_by(|(k, _)| k.cmp(key)) {
                        entries.remove(i);
                    }
                }
            }
        }

        let generation = self.generation().checked_add(1)
            .ok_or(PersistentError::Storage(ManifestError::GenerationExhausted))?;
        let mut pages = Vec::new();
        let root = Self::build(&mut self.publisher, &entries, generation, &mut pages)?;
    /// Build a balanced on-disk B-tree with 4096-byte-checked layouts.
    /// Key count alone is insufficient: eight records may each fit alone but
    /// overflow one leaf. Plan *before* allocating page IDs; if a candidate
    /// does not fit, attempt a different separator count and then height.
    fn build(
        publisher: &mut RootPublisher,
        sorted: &[(Vec<u8>, Vec<u8>)], generation: u64,
        pages: &mut Vec<DiskPage>,
    ) -> Result<u64> {
        let mut height = 0usize;
        loop {
            if sorted.len() <= Self::max_keys(height) {
                if let Some(layout) = Self::plan(sorted, generation, height) {
                    return Self::emit(publisher, sorted, generation, pages, &layout);
                }
            }
            height += 1;
            if height >= usize::BITS as usize || Self::min_keys(height) > sorted.len() {
                return Err(PersistentError::RecordTooLarge);
            }
        }
    }

    fn max_keys(height: usize) -> usize {
        let mut count = 8usize;
        for _ in 0..height {
            count = count.saturating_mul(9).saturating_add(8);
        }
        count
    }

    fn min_keys(height: usize) -> usize {
        let mut count = 1usize;
        for _ in 0..height {
            count = count.saturating_mul(2).saturating_add(1);
        }
        count
    }

    /// The planner never changes the publisher or the committed tree. It
    /// uses real page encoding with safe placeholder IDs for byte capacity.
    fn plan(
        sorted: &[(Vec<u8>, Vec<u8>)], generation: u64, height: usize,
    ) -> Option<PageLayout> {
        if height == 0 {
            if sorted.len() > 8 { return None; }
            let candidate = DiskPage {
                id: 1, generation, entries: sorted.to_vec(), children: Vec::new(),
            };
            return btree_disk::encode(&candidate).ok().map(|_| PageLayout::Leaf);
        }

        let child_min = Self::min_keys(height - 1);
        let child_max = Self::max_keys(height - 1);
        for separators in 1usize..=8 {
            if sorted.len() < separators { break; }
            let nchildren = separators + 1;
            let remaining = sorted.len() - separators;
            if remaining < child_min.saturating_mul(nchildren)
                || remaining > child_max.saturating_mul(nchildren) {
                continue;
            }
            let per_child = remaining / nchildren;
            let extra = remaining % nchildren;
            if per_child < child_min || per_child + usize::from(extra > 0) > child_max {
                continue;
            }

            let mut cursor = 0;
            let mut entries = Vec::with_capacity(separators);
            let mut parts = Vec::with_capacity(nchildren);
            let mut feasible = true;
            for i in 0..nchildren {
                let count = per_child + usize::from(i < extra);
                let child = match Self::plan(
                    &sorted[cursor..cursor + count], generation, height - 1
                ) {
                    Some(layout) => layout,
                    None => { feasible = false; break; }
                };
                parts.push((count, child));
                cursor += count;
                if i < separators {
                    entries.push(sorted[cursor].clone());
                    cursor += 1;
                }
            }
            if !feasible { continue; }
            debug_assert_eq!(cursor, sorted.len());
            let sample = DiskPage {
                id: 1, generation, entries,
                children: (0..nchildren).map(|i| i as u64 + 2).collect(),
            };
            if btree_disk::encode(&sample).is_ok() {
                return Some(PageLayout::Branch(parts));
            }
        }
        None
    }

    /// Materialize only a fully verified layout; preserve in-order positions
    /// and uniform leaf depth with new append-only page IDs.
    fn emit(
        publisher: &mut RootPublisher, sorted: &[(Vec<u8>, Vec<u8>)],
        generation: u64, pages: &mut Vec<DiskPage>, layout: &PageLayout,
    ) -> Result<u64> {
        match layout {
            PageLayout::Leaf => {
                let id = publisher.allocate_page_id()?;
                pages.push(DiskPage {
                    id, generation, entries: sorted.to_vec(), children: Vec::new(),
                });
                Ok(id)
            }
            PageLayout::Branch(parts) => {
                let mut entries = Vec::with_capacity(parts.len() - 1);
                let mut children = Vec::with_capacity(parts.len());
                let mut cursor = 0;
                for (i, (size, child_layout)) in parts.iter().enumerate() {
                    let child = Self::emit(
                        publisher, &sorted[cursor..cursor + *size],
                        generation, pages, child_layout,
                    )?;
                    children.push(child);
                    cursor += *size;
                    if i + 1 < parts.len() {
                        entries.push(sorted[cursor].clone());
                        cursor += 1;
                    }
                }
                debug_assert_eq!(cursor, sorted.len());
                let id = publisher.allocate_page_id()?;
                pages.push(DiskPage { id, generation, entries, children });
                Ok(id)
            }
        }
    }
}


#[cfg(test)]
mod range_pruning_unit_tests {
    use super::*;
    use std::collections::HashMap;

    fn graph() -> HashMap<u64, DiskPage> {
        let leaf = |id, entries: Vec<(&[u8], &[u8])>| DiskPage {
            id, generation: 1,
            entries: entries.into_iter().map(|(k, v)| (k.to_vec(), v.to_vec())).collect(),
            children: Vec::new(),
        };
        HashMap::from([
            (1, DiskPage {
                id: 1, generation: 1,
                entries: vec![
                    (b"m".to_vec(), b"M".to_vec()),
                    (b"t".to_vec(), b"T".to_vec()),
                ],
                children: vec![2, 3, 4],
            }),
            (2, leaf(2, vec![(b"a", b"A"), (b"b", b"B")])),
            (3, leaf(3, vec![(b"p", b"P"), (b"q", b"Q")])),
            (4, leaf(4, vec![(b"z", b"Z")])),
        ])
    }

    fn bounded(
        lower: Option<&[u8]>, upper: Option<&[u8]>,
    ) -> (Vec<u64>, Vec<Vec<u8>>) {
        let graph = graph();
        let mut visited = Vec::new();
        let mut result = Vec::new();
        let mut fetch = |id| {
            visited.push(id);
            Ok(graph.get(&id).expect("known mock page").clone())
        };
        PersistentBTree::walk_range(&mut fetch, 1, lower, upper, &mut result).unwrap();
        (visited, result.into_iter().map(|(key, _)| key).collect())
    }

    #[test]
    fn exact_separator_does_not_read_adjacent_children() {
        let (visited, keys) = bounded(Some(b"m"), Some(b"m"));
        assert_eq!(visited, vec![1]);
        assert_eq!(keys, vec![b"m".to_vec()]);
    }

    #[test]
    fn left_bounded_scan_skips_two_disjoint_subtrees() {
        let (visited, keys) = bounded(Some(b"a"), Some(b"b"));
        assert_eq!(visited, vec![1, 2]);
        assert_eq!(keys, vec![b"a".to_vec(), b"b".to_vec()]);
    }

    #[test]
    fn right_bounded_scan_skips_left_subtree_and_keeps_separator() {
        let (visited, keys) = bounded(Some(b"q"), Some(b"z"));
        assert_eq!(visited, vec![1, 3, 4]);
        assert_eq!(keys, vec![b"q".to_vec(), b"t".to_vec(), b"z".to_vec()]);
    }

    #[test]
    fn unbounded_range_visits_whole_tree_in_order() {
        let (visited, keys) = bounded(None, None);
        assert_eq!(visited, vec![1, 2, 3, 4]);
        assert_eq!(keys, [b"a", b"b", b"m", b"p", b"q", b"t", b"z"]
            .into_iter().map(|x| x.to_vec()).collect::<Vec<_>>());
    }
}
