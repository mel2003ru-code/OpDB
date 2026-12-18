//! Experimental persistent ordered B-tree operations over immutable COW pages.
//!
//! Correctness-first v0: each successful batch rebuilds a balanced page tree
//! from the prior committed key order. All new pages are appended; the atomic
//! manifest publishes only after durable page and directory sync. This is
//! deliberately O(n) per batch, not a read/write performance claim.
//! Unlike the model tests this implementation uses a sorted Vec, not BTreeMap.

use crate::btree_disk::{self, DiskPage};
use crate::btree_manifest::{CommitBoundary, ManifestError, RootManifest, RootPublisher};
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
#[derive(Clone)]
enum PageLayout {
    Leaf,
    Branch(Vec<(usize, PageLayout)>),
}

pub struct PersistentBTree {
    publisher: RootPublisher,
    poisoned: bool,
    committed_len: usize,
}

impl PersistentBTree {
    /// Cache configuration does not change committed state or clear poisoning.
    pub fn configure_page_cache(&mut self, policy: crate::btree_disk::CachePolicy, budget_bytes: usize) -> Result<()> {
        self.ensure_healthy()?;
        self.publisher.configure_page_cache(policy, budget_bytes)?;
        Ok(())
    }

    pub fn page_cache_stats(&self) -> crate::btree_disk::PageCacheStats {
        self.publisher.page_cache_stats()
    }

    pub fn create(page_path: impl AsRef<Path>, manifest_path: impl AsRef<Path>) -> Result<Self> {
        let mut publisher = RootPublisher::create(page_path, manifest_path)?;
        let id = publisher.allocate_page_id()?;
        publisher.publish(&[DiskPage {
            id, generation: 1, entries: Vec::new(), children: Vec::new(),
        }], id)?;
        Ok(Self { publisher, committed_len: 0, poisoned: false })
    }

    pub fn open(page_path: impl AsRef<Path>, manifest_path: impl AsRef<Path>) -> Result<Self> {
        // The validated reachability traversal already counted every stored
        // record; do not walk the tree a second time just to count rows.
        let (publisher, committed_len) =
            RootPublisher::open_with_row_count(page_path, manifest_path)?;
        Ok(Self { publisher, committed_len, poisoned: false })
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

    /// Inclusive ordered range scan. Skip whole child subtrees when their
    /// separator bounds cannot intersect the query. The count is diagnostic
    /// evidence of actual page reads, not a latency or durability claim.
    pub fn range_with_page_count(
        &mut self, lower: Option<&[u8]>, upper: Option<&[u8]>,
    ) -> Result<(Vec<(Vec<u8>, Vec<u8>)>, usize)> {
        self.ensure_healthy()?;
        if matches!((lower, upper), (Some(a), Some(b)) if a > b) {
            return Ok((Vec::new(), 0));
        }
        let root = self.publisher.root().expect("published root").root_id;
        let mut results = Vec::new();
        let mut pages = 0usize;
        if let Err(error) = Self::walk_range(
            &mut self.publisher, root, lower, upper, &mut results, &mut pages,
        ) {
            self.poisoned = true;
            return Err(PersistentError::Storage(error));
        }
        Ok((results, pages))
    }

    fn walk_range(
        publisher: &mut RootPublisher, id: u64,
        lower: Option<&[u8]>, upper: Option<&[u8]>,
        out: &mut Vec<(Vec<u8>, Vec<u8>)>, visited: &mut usize,
    ) -> std::result::Result<(), ManifestError> {
        let page = publisher.read_page(id)?;
        *visited += 1;
        let has_children = !page.children.is_empty();
        for (index, (key, value)) in page.entries.iter().enumerate() {
            if has_children {
                // Child index is strictly between the previous and current
                // separator. Equal query bounds cannot intersect it.
                let past_lower = index == 0
                    || upper.is_none_or(|hi| hi > page.entries[index - 1].0.as_slice());
                let before_upper = lower.is_none_or(|lo| lo < key.as_slice());
                if past_lower && before_upper {
                    Self::walk_range(
                        publisher, page.children[index],
                        lower, upper, out, visited,
                    )?;
                }
            }
            if lower.is_none_or(|lo| key.as_slice() >= lo)
                && upper.is_none_or(|hi| key.as_slice() <= hi)
            {
                out.push((key.clone(), value.clone()));
            }
        }
        if has_children {
            let last = page.entries.last().expect("validated nonempty branch");
            if upper.is_none_or(|hi| hi > last.0.as_slice()) {
                Self::walk_range(
                    publisher, *page.children.last().unwrap(),
                    lower, upper, out, visited,
                )?;
            }
        }
        Ok(())
    }

    pub fn range(
        &mut self, lower: Option<&[u8]>, upper: Option<&[u8]>,
    ) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        self.range_with_page_count(lower, upper).map(|(rows, _)| rows)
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

    fn mutation_key(mutation: &Mutation) -> &[u8] {
        match mutation {
            Mutation::Put(key, _) | Mutation::Delete(key) => key,
        }
    }

    /// Read only the published root-to-key path, without allocating any
    /// IDs or modifying durable bytes. A larger value that cannot be encoded
    /// in its current node falls back to the full size-aware rebuild.
    fn plan_existing_replacement(
        &mut self, key: &[u8], value: &[u8], generation: u64,
    ) -> Result<Option<Vec<(DiskPage, Option<usize>)>>> {
        let mut current_id = self.publisher.root().expect("published root").root_id;
        let mut path = Vec::new();
        loop {
            let page = self.read_page(current_id)?;
            match page.entries.binary_search_by(|(k, _)| k.as_slice().cmp(key)) {
                Ok(index) => {
                    let mut modified = page;
                    modified.entries[index].1 = value.to_vec();
                    let old_id = modified.id;
                    modified.id = 1; // same encoded width as every real page ID
                    modified.generation = generation;
                    let fits = btree_disk::encode(&modified).is_ok();
                    modified.id = old_id;
                    if !fits { return Ok(None); }
                    path.push((modified, None));
                    return Ok(Some(path));
                }
                Err(_) if page.children.is_empty() => return Ok(None),
                Err(index) => {
                    current_id = page.children[index];
                    path.push((page, Some(index)));
                }
            }
        }
    }

    /// Rebuild only the modified node and ancestors, bottom-up. Every old
    /// sibling/subtree retains its original immutable page ID and generation.
    fn emit_replacement_path(
        &mut self, path: Vec<(DiskPage, Option<usize>)>, generation: u64,
    ) -> Result<(Vec<DiskPage>, u64)> {
        let mut pages = Vec::with_capacity(path.len());
        let mut new_child = None::<u64>;
        for (mut page, chosen_child) in path.into_iter().rev() {
            if let Some(index) = chosen_child {
                page.children[index] = new_child.expect("new child page");
            }
            page.generation = generation;
            page.id = self.publisher.allocate_page_id()?;
            new_child = Some(page.id);
            pages.push(page);
        }
        Ok((pages, new_child.expect("replacement path contains a page")))
    }

    /// Read-only plan for a batch of replacements of existing keys. Each
    /// unique key is located by binary search; shared ancestors are merged so
    /// each modified page is copied once. Returns `None` when any key is
    /// absent (insertion) or a modified page no longer encodes in place.
    fn plan_existing_replacements(
        &mut self, replacements: &[(&[u8], &[u8])], generation: u64,
    ) -> Result<Option<Vec<(DiskPage, Vec<(usize, u64)>)>>> {
        let mut nodes = std::collections::HashMap::<u64, (DiskPage, Vec<(usize, u64)>)>::new();
        let mut order = Vec::<u64>::new();
        for (key, value) in replacements {
            let mut current_id = self.publisher.root().expect("published root").root_id;
            let mut path = Vec::new();
            loop {
                let page = self.read_page(current_id)?;
                match page.entries.binary_search_by(|(k, _)| k.as_slice().cmp(key)) {
                    Ok(index) => {
                        // Accumulate onto the already-planned copy of this page
                        // when an earlier key in the batch touched it, so no
                        // replacement is silently discarded.
                        if let Some((stored, _)) = nodes.get_mut(&page.id) {
                            stored.entries[index].1 = value.to_vec();
                        } else {
                            let mut modified = page;
                            modified.entries[index].1 = value.to_vec();
                            order.push(modified.id);
                            nodes.insert(modified.id, (modified, Vec::new()));
                        }
                        path.push((current_id, None));
                        break;
                    }
                    Err(_) if page.children.is_empty() => return Ok(None),
                    Err(index) => {
                        current_id = page.children[index];
                        path.push((page.id, Some(index)));
                    }
                }
            }
            // Record the path root-first; the leaf is the last element.
            let mut child_id = None::<u64>;
            for (page_id, chosen_child) in path.into_iter().rev() {
                if !nodes.contains_key(&page_id) {
                    let page = self.read_page(page_id)?;
                    order.push(page_id);
                    nodes.insert(page_id, (page, Vec::new()));
                }
                let entry = nodes.get_mut(&page_id).expect("planned page");
                if let Some(index) = chosen_child {
                    let new_child = child_id.expect("new child page");
                    if !entry.1.iter().any(|(slot, _)| *slot == index) {
                        entry.1.push((index, new_child));
                    }
                }
                child_id = Some(page_id);
            }
        }
        // Validate every accumulated page against the real codec before any
        // page ID is allocated. Any overflow falls back to the full rebuild.
        for (page, _) in nodes.values() {
            let mut sample = page.clone();
            let old_id = sample.id;
            sample.id = 1; // same encoded width as every real page ID
            sample.generation = generation;
            let fits = btree_disk::encode(&sample).is_ok();
            sample.id = old_id;
            if !fits { return Ok(None); }
        }
        // Emit deepest pages first so every parent can reference its new
        // children. `order` is root-first, so reverse it; within a level,
        // sort by depth so a parent never precedes a descendant.
        let mut depths = std::collections::HashMap::<u64, usize>::new();
        let mut stack = vec![(self.publisher.root().expect("published root").root_id, 0usize)];
        while let Some((id, depth)) = stack.pop() {
            if depths.insert(id, depth).is_some() { continue; }
            if let Some((page, _)) = nodes.get(&id) {
                for child in &page.children {
                    stack.push((*child, depth + 1));
                }
            }
        }
        let mut merged = Vec::with_capacity(order.len());
        for page_id in order.into_iter().rev() {
            merged.push(nodes.remove(&page_id).expect("planned page"));
        }
        merged.sort_by(|a, b| {
            depths.get(&b.0.id).copied().unwrap_or(0)
                .cmp(&depths.get(&a.0.id).copied().unwrap_or(0))
        });
        Ok(Some(merged))
    }

    /// Emit a merged replacement plan bottom-up. Each modified page is
    /// allocated once; unmodified siblings keep their original page IDs.
    fn emit_replacement_plan(
        &mut self, plan: Vec<(DiskPage, Vec<(usize, u64)>)>, generation: u64,
    ) -> Result<(Vec<DiskPage>, u64)> {
        let mut pages = Vec::with_capacity(plan.len());
        let mut new_ids = std::collections::HashMap::<u64, u64>::new();
        let mut root = None::<u64>;
        for (mut page, children) in plan {
            for (slot, old_child) in children {
                let new_child = new_ids.get(&old_child).copied()
                    .expect("child page emitted before parent");
                page.children[slot] = new_child;
            }
            page.generation = generation;
            let old_id = page.id;
            page.id = self.publisher.allocate_page_id()?;
            new_ids.insert(old_id, page.id);
            root = Some(page.id);
            pages.push(page);
        }
        Ok((pages, root.expect("replacement plan contains a page")))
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
        if ops.is_empty() { return Ok(self.committed_len); }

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
        // Fast path: a batch consisting only of replacements of existing
        // keys. This keeps the verified disk/manifest commit protocol but
        // appends only the modified pages and their shared ancestors. Inserts,
        // deletes and overflow retain the previous full-tree builder.
        //
        // A single-key Put keeps the original root-to-key path: it reads only
        // that path (so cached reads stay at zero and uncached reads equal the
        // warmed path reads) and never walks the whole tree. Multi-key batches
        // use the shared-ancestor planner, which reads each touched page once.
        if ops.iter().all(|op| matches!(op, Mutation::Put(_, _))) {
            let generation = self.generation().checked_add(1)
                .ok_or(PersistentError::Storage(ManifestError::GenerationExhausted))?;
            if let [Mutation::Put(key, value)] = ops {
                if let Some(path) = self.plan_existing_replacement(key, value, generation)? {
                    let (pages, root) = self.emit_replacement_path(path, generation)?;
                    if let Err(error) = self.publisher.publish_with_hook(&pages, root, hook) {
                        self.poisoned = true;
                        return Err(PersistentError::Storage(error));
                    }
                    return Ok(self.committed_len);
                }
            } else {
                let mut scheduled: Vec<(usize, &Mutation)> = ops.iter().enumerate().collect();
                scheduled.sort_unstable_by(|(a_index, a), (b_index, b)| {
                    Self::mutation_key(a).cmp(Self::mutation_key(b))
                        .then(a_index.cmp(b_index))
                });
                let mut unique = Vec::<(&[u8], &[u8])>::with_capacity(scheduled.len());
                for (_, mutation) in scheduled {
                    let Mutation::Put(key, value) = mutation else { unreachable!() };
                    if unique.last().is_some_and(|(previous, _)| *previous == key.as_slice()) {
                        *unique.last_mut().unwrap() = (key.as_slice(), value.as_slice());
                    } else {
                        unique.push((key.as_slice(), value.as_slice()));
                    }
                }
                if let Some(plan) = self.plan_existing_replacements(&unique, generation)? {
                    let (pages, root) = self.emit_replacement_plan(plan, generation)?;
                    if let Err(error) = self.publisher.publish_with_hook(&pages, root, hook) {
                        self.poisoned = true;
                        return Err(PersistentError::Storage(error));
                    }
                    return Ok(self.committed_len);
                }
            }
        }

        // A batch can include many unordered edits and repeated keys. Sort
        // changes once, keep the last mutation for each key (exact sequential
        // semantics), then merge with the existing ordered records in O(n+m)
        // after sorting. No disk pages change until publish_with_hook.
        let mut scheduled: Vec<(usize, &Mutation)> = ops.iter().enumerate().collect();
        scheduled.sort_unstable_by(|(a_index, a), (b_index, b)| {
            Self::mutation_key(a).cmp(Self::mutation_key(b))
                .then(a_index.cmp(b_index))
        });
        let mut unique = Vec::<&Mutation>::with_capacity(scheduled.len());
        for (_, mutation) in scheduled {
            if unique.last().is_some_and(|previous| {
                Self::mutation_key(previous) == Self::mutation_key(mutation)
            }) {
                *unique.last_mut().unwrap() = mutation;
            } else {
                unique.push(mutation);
            }
        }

        let mut current = self.entries()?.into_iter().peekable();
        let mut entries = Vec::with_capacity(current.len().saturating_add(unique.len()));
        for mutation in unique {
            let key = Self::mutation_key(mutation);
            while current.peek().is_some_and(|(old, _)| old.as_slice() < key) {
                entries.push(current.next().unwrap());
            }
            if current.peek().is_some_and(|(old, _)| old.as_slice() == key) {
                // Both a Put and a Delete replace the preceding stored value.
                current.next();
            }
            if let Mutation::Put(key, value) = mutation {
                entries.push((key.clone(), value.clone()));
            }
        }
        entries.extend(current);

        let generation = self.generation().checked_add(1)
            .ok_or(PersistentError::Storage(ManifestError::GenerationExhausted))?;
        let mut pages = Vec::new();
        let root = Self::build(&mut self.publisher, &entries, generation, &mut pages)?;
        if let Err(error) = self.publisher.publish_with_hook(&pages, root, hook) {
            self.poisoned = true;
            return Err(PersistentError::Storage(error));
        }
        self.committed_len = entries.len();
        Ok(self.committed_len)
    }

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

    /// Plan in memory using the real v0 page codec. Unlike count-balanced
    /// partitioning this explores nonuniform child lengths, which are needed
    /// for keys and values of different encoded sizes. A shared memo avoids
    /// revisiting the same range/height during backtracking.
    fn plan(
        sorted: &[(Vec<u8>, Vec<u8>)], generation: u64, height: usize,
    ) -> Option<PageLayout> {
        let mut memo = std::collections::HashMap::new();
        Self::plan_memo(sorted, generation, height, &mut memo)
    }

    fn plan_memo(
        sorted: &[(Vec<u8>, Vec<u8>)], generation: u64, height: usize,
        memo: &mut std::collections::HashMap<(usize, usize, usize), Option<PageLayout>>,
    ) -> Option<PageLayout> {
        let key = (sorted.as_ptr() as usize, sorted.len(), height);
        if let Some(cached) = memo.get(&key) { return cached.clone(); }

        let answer = if height == 0 {
            if sorted.len() > 8 {
                None
            } else {
                let candidate = DiskPage {
                    id: 1, generation, entries: sorted.to_vec(), children: Vec::new(),
                };
                btree_disk::encode(&candidate).ok().map(|_| PageLayout::Leaf)
            }
        } else {
            let child_min = Self::min_keys(height - 1);
            let child_max = Self::max_keys(height - 1);
            (1usize..=8).find_map(|separators| {
                let nchildren = separators + 1;
                if sorted.len() < separators
                    || sorted.len() - separators < child_min.saturating_mul(nchildren)
                    || sorted.len() - separators > child_max.saturating_mul(nchildren)
                {
                    return None;
                }
                Self::plan_children(
                    sorted, generation, height, nchildren, 0,
                    &mut Vec::new(), &mut Vec::new(), memo,
                )
            })
        };
        memo.insert(key, answer.clone());
        answer
    }

    /// Partition the same ordered input into equal-depth children, trying
    /// counts nearest an even split first, then byte-dependent alternatives.
    fn plan_children(
        sorted: &[(Vec<u8>, Vec<u8>)], generation: u64, height: usize,
        children_left: usize, cursor: usize,
        parts: &mut Vec<(usize, PageLayout)>,
        separators: &mut Vec<(Vec<u8>, Vec<u8>)>,
        memo: &mut std::collections::HashMap<(usize, usize, usize), Option<PageLayout>>,
    ) -> Option<PageLayout> {
        let child_min = Self::min_keys(height - 1);
        let child_max = Self::max_keys(height - 1);
        let n_after = children_left - 1;
        let remaining = sorted.len().checked_sub(cursor)?;
        let reserve_separators = n_after;
        let low = child_min.max(remaining.saturating_sub(
            reserve_separators.saturating_add(n_after.saturating_mul(child_max)),
        ));
        let high = child_max.min(remaining.checked_sub(
            reserve_separators.saturating_add(n_after.saturating_mul(child_min)),
        )?);
        if low > high { return None; }

        let equal_target = (remaining - reserve_separators) / children_left;
        let mut counts: Vec<usize> = (low..=high).collect();
        counts.sort_unstable_by_key(|count| (count.abs_diff(equal_target), *count));
        for count in counts {
            let end = cursor + count;
            let child = match Self::plan_memo(
                &sorted[cursor..end], generation, height - 1, memo,
            ) {
                Some(child) => child,
                None => continue,
            };
            parts.push((count, child));
            if n_after == 0 {
                if end == sorted.len() && separators.len() + 1 == parts.len() {
                    let sample = DiskPage {
                        id: 1, generation, entries: separators.clone(),
                        children: (0..parts.len()).map(|i| i as u64 + 2).collect(),
                    };
                    if btree_disk::encode(&sample).is_ok() {
                        return Some(PageLayout::Branch(parts.clone()));
                    }
                }
            } else {
                // A separator is a key/value *stored in this parent page*,
                // so its byte size affects the feasible split.
                separators.push(sorted[end].clone());
                if let Some(layout) = Self::plan_children(
                    sorted, generation, height, n_after, end + 1,
                    parts, separators, memo,
                ) {
                    return Some(layout);
                }
                separators.pop();
            }
            parts.pop();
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
