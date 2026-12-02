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

    /// Traverse only subtrees whose key intervals overlap the requested range.
    /// The committed tree is fully validated on open; visited pages are still
    /// read with their checksums verified on every access. No caching is used,
    /// preserving fail-closed detection of externally damaged visited pages.
    fn walk_range(
        &mut self, id: u64, lower: Option<&[u8]>, upper: Option<&[u8]>,
        out: &mut Vec<(Vec<u8>, Vec<u8>)>,
    ) -> Result<()> {
        let page = self.read_page(id)?;
        for i in 0..page.entries.len() {
            if !page.children.is_empty() {
                // Child i contains keys strictly between separators i-1 and i.
                let overlaps = lower.is_none_or(|lo| page.entries[i].0.as_slice() > lo)
                    && upper.is_none_or(|hi| i == 0
                        || page.entries[i - 1].0.as_slice() < hi);
                if overlaps {
                    self.walk_range(page.children[i], lower, upper, out)?;
                }
            }
            let (key, value) = &page.entries[i];
            if lower.is_none_or(|lo| key.as_slice() >= lo)
                && upper.is_none_or(|hi| key.as_slice() <= hi)
            {
                out.push((key.clone(), value.clone()));
            }
            if upper.is_some_and(|hi| key.as_slice() >= hi) {
                return Ok(());
            }
        }
        if let Some(&last_child) = page.children.last() {
            // The final child contains keys strictly greater than the last key.
            let overlaps = page.entries.last().is_none_or(|(key, _)| {
                upper.is_none_or(|hi| key.as_slice() < hi)
            });
            if overlaps {
                self.walk_range(last_child, lower, upper, out)?;
            }
        }
        Ok(())
    }

    pub fn range(
        &mut self, lower: Option<&[u8]>, upper: Option<&[u8]>,
    ) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        self.ensure_healthy()?;
        if matches!((lower, upper), (Some(a), Some(b)) if a > b) {
            return Ok(Vec::new());
        }
        let root = self.publisher.root().expect("published root").root_id;
        let mut results = Vec::new();
        self.walk_range(root, lower, upper, &mut results)?;
        Ok(results)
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
        if let Err(error) = self.publisher.publish_with_hook(&pages, root, hook) {
            self.poisoned = true;
            return Err(PersistentError::Storage(error));
        }
        Ok(entries.len())
    }

    /// Build a balanced on-disk B-tree. Every leaf has the same depth.
    /// Each page holds at most eight entries (and nine child pointers).
    fn build(
        publisher: &mut RootPublisher,
        sorted: &[(Vec<u8>, Vec<u8>)], generation: u64,
        pages: &mut Vec<DiskPage>,
    ) -> Result<u64> {
        let mut height = 0usize;
        let mut capacity = 8usize;
        while sorted.len() > capacity {
            height += 1;
            capacity = capacity.saturating_mul(9).saturating_add(8);
        }
        Self::build_height(publisher, sorted, generation, pages, height)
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

    fn build_height(
        publisher: &mut RootPublisher, sorted: &[(Vec<u8>, Vec<u8>)],
        generation: u64, pages: &mut Vec<DiskPage>, height: usize,
    ) -> Result<u64> {
        if height == 0 {
            let sample = DiskPage {
                id: 1, generation, entries: sorted.to_vec(), children: Vec::new(),
            };
            if btree_disk::encode(&sample).is_err() {
                return Err(PersistentError::RecordTooLarge);
            }
            let id = publisher.allocate_page_id()?;
            pages.push(DiskPage { id, ..sample });
            return Ok(id);
        }

        // A non-root child must have at least one key per level. Choose
        // enough separators so no child exceeds its level's capacity.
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
            let mut children = Vec::with_capacity(nchildren);
            let mut entries = Vec::with_capacity(separators);
            for i in 0..nchildren {
                let count = per_child + usize::from(i < extra);
                let child = Self::build_height(
                    publisher, &sorted[cursor..cursor + count],
                    generation, pages, height - 1,
                )?;
                children.push(child);
                cursor += count;
                if i < separators {
                    entries.push(sorted[cursor].clone());
                    cursor += 1;
                }
            }
            debug_assert_eq!(cursor, sorted.len());
            let id = publisher.allocate_page_id()?;
            let page = DiskPage { id, generation, entries, children };
            if btree_disk::encode(&page).is_err() {
                return Err(PersistentError::RecordTooLarge);
            }
            pages.push(page);
            return Ok(id);
        }
        Err(PersistentError::RecordTooLarge)
    }
}
