//! Experimental in-memory B-tree backed by logical pages.
//!
//! Keys use lexicographic byte ordering. This module does not persist pages.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BTreeError {
    InvalidDegree,
}

#[derive(Debug, Default)]
struct Node {
    entries: Vec<(Vec<u8>, Vec<u8>)>,
    children: Vec<usize>,
}

impl Node {
    fn is_leaf(&self) -> bool {
        self.children.is_empty()
    }
}

/// A B-tree of byte keys and values stored in an append-only logical page arena.
#[derive(Debug)]
pub struct BTree {
    nodes: Vec<Node>,
    root: usize,
    min_degree: usize,
    max_keys: usize,
    len: usize,
}

impl BTree {
    /// Create an empty tree. The minimum degree must be at least two.
    pub fn new(min_degree: usize) -> Result<Self, BTreeError> {
        let max_keys = min_degree
            .checked_mul(2)
            .and_then(|n| n.checked_sub(1))
            .filter(|_| min_degree >= 2)
            .ok_or(BTreeError::InvalidDegree)?;
        Ok(Self {
            nodes: vec![Node::default()],
            root: 0,
            min_degree,
            max_keys,
            len: 0,
        })
    }

    /// Number of distinct keys in the tree.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether the tree has no entries.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Find a value by its byte key.
    pub fn get(&self, key: &[u8]) -> Option<&[u8]> {
        let mut page = self.root;
        loop {
            let node = &self.nodes[page];
            match node.entries.binary_search_by(|(candidate, _)| candidate.as_slice().cmp(key)) {
                Ok(index) => return Some(node.entries[index].1.as_slice()),
                Err(_index) if node.is_leaf() => return None,
                Err(index) => page = node.children[index],
            }
        }
    }

    /// Insert a key or replace its value, returning the previous value if present.
    pub fn insert(&mut self, key: Vec<u8>, value: Vec<u8>) -> Option<Vec<u8>> {
        if self.nodes[self.root].entries.len() == self.max_keys {
            let old_root = self.root;
            self.root = self.nodes.len();
            self.nodes.push(Node { entries: Vec::new(), children: vec![old_root] });
            self.split_child(self.root, 0);
        }
        let root = self.root;
        let old = self.insert_non_full(root, key, value);
        if old.is_none() {
            self.len += 1;
        }
        old
    }

    /// Remove a key and return its value, if present.
    pub fn remove(&mut self, key: &[u8]) -> Option<Vec<u8>> {
        let removed = self.remove_from(self.root, key);
        if removed.is_some() {
            self.len -= 1;
        }
        if !self.nodes[self.root].is_leaf() && self.nodes[self.root].entries.is_empty() {
            self.root = self.nodes[self.root].children[0];
        }
        removed
    }

    /// Return all key/value pairs in ascending key order.
    pub fn entries(&self) -> Vec<(Vec<u8>, Vec<u8>)> {
        let mut out = Vec::with_capacity(self.len);
        self.collect_entries(self.root, &mut out);
        out
    }

    /// Return entries within inclusive optional byte-key bounds, in key order.
    /// Subtrees that cannot intersect the requested interval are skipped.
    pub fn range(&self, lower: Option<&[u8]>, upper: Option<&[u8]>) -> Vec<(Vec<u8>, Vec<u8>)> {
        if matches!((lower, upper), (Some(low), Some(high)) if low > high) {
            return Vec::new();
        }
        let mut out = Vec::new();
        self.collect_range(self.root, lower, upper, &mut out);
        out
    }

    fn split_child(&mut self, parent: usize, child_index: usize) {
        let child_page = self.nodes[parent].children[child_index];
        let (median, right) = {
            let child = &mut self.nodes[child_page];
            let right_entries = child.entries.split_off(self.min_degree);
            let median = child.entries.pop().expect("full child has a median");
            let right_children = if child.is_leaf() { Vec::new() } else { child.children.split_off(self.min_degree) };
            (median, Node { entries: right_entries, children: right_children })
        };
        let right_page = self.nodes.len();
        self.nodes.push(right);
        let parent_node = &mut self.nodes[parent];
        parent_node.entries.insert(child_index, median);
        parent_node.children.insert(child_index + 1, right_page);
    }

    fn remove_from(&mut self, page: usize, key: &[u8]) -> Option<Vec<u8>> {
        let search = self.nodes[page]
            .entries
            .binary_search_by(|(candidate, _)| candidate.as_slice().cmp(key));
        if let Ok(index) = search {
            if self.nodes[page].is_leaf() {
                return Some(self.nodes[page].entries.remove(index).1);
            }
            let left = self.nodes[page].children[index];
            let right = self.nodes[page].children[index + 1];
            if self.nodes[left].entries.len() >= self.min_degree {
                let (predecessor_key, predecessor_value) = self.take_max(left);
                return Some(std::mem::replace(
                    &mut self.nodes[page].entries[index],
                    (predecessor_key, predecessor_value),
                ).1);
            }
            if self.nodes[right].entries.len() >= self.min_degree {
                let (successor_key, successor_value) = self.take_min(right);
                return Some(std::mem::replace(
                    &mut self.nodes[page].entries[index],
                    (successor_key, successor_value),
                ).1);
            }
            self.merge_children(page, index);
            let merged = self.nodes[page].children[index];
            return self.remove_from(merged, key);
        }

        if self.nodes[page].is_leaf() {
            return None;
        }
        let mut child_index = search.unwrap_err();
        let child = self.nodes[page].children[child_index];
        if self.nodes[child].entries.len() == self.min_degree - 1 {
            if child_index > 0 {
                let left_sibling = self.nodes[page].children[child_index - 1];
                if self.nodes[left_sibling].entries.len() >= self.min_degree {
                    self.borrow_from_previous(page, child_index);
                } else if child_index < self.nodes[page].entries.len() {
                    let right_sibling = self.nodes[page].children[child_index + 1];
                    if self.nodes[right_sibling].entries.len() >= self.min_degree {
                        self.borrow_from_next(page, child_index);
                    } else {
                        self.merge_children(page, child_index - 1);
                        child_index -= 1;
                    }
                } else {
                    self.merge_children(page, child_index - 1);
                    child_index -= 1;
                }
            } else {
                let right_sibling = self.nodes[page].children[1];
                if self.nodes[right_sibling].entries.len() >= self.min_degree {
                    self.borrow_from_next(page, child_index);
                } else {
                    self.merge_children(page, child_index);
                }
            }
        }
        let next_page = self.nodes[page].children[child_index];
        self.remove_from(next_page, key)
    }

    fn take_max(&mut self, page: usize) -> (Vec<u8>, Vec<u8>) {
        if self.nodes[page].is_leaf() {
            return self.nodes[page].entries.pop().expect("nonempty subtree");
        }
        let mut index = self.nodes[page].children.len() - 1;
        let child = self.nodes[page].children[index];
        if self.nodes[child].entries.len() == self.min_degree - 1 {
            let left = self.nodes[page].children[index - 1];
            if self.nodes[left].entries.len() >= self.min_degree {
                self.borrow_from_previous(page, index);
            } else {
                self.merge_children(page, index - 1);
                index -= 1;
            }
        }
        let next = self.nodes[page].children[index];
        self.take_max(next)
    }

    fn take_min(&mut self, page: usize) -> (Vec<u8>, Vec<u8>) {
        if self.nodes[page].is_leaf() {
            return self.nodes[page].entries.remove(0);
        }
        let child = self.nodes[page].children[0];
        if self.nodes[child].entries.len() == self.min_degree - 1 {
            let right = self.nodes[page].children[1];
            if self.nodes[right].entries.len() >= self.min_degree {
                self.borrow_from_next(page, 0);
            } else {
                self.merge_children(page, 0);
            }
        }
        let next = self.nodes[page].children[0];
        self.take_min(next)
    }

    fn borrow_from_previous(&mut self, parent: usize, child_index: usize) {
        let left_page = self.nodes[parent].children[child_index - 1];
        let child_page = self.nodes[parent].children[child_index];
        let replacement = self.nodes[left_page].entries.pop().expect("lending sibling is nonempty");
        let separator = std::mem::replace(&mut self.nodes[parent].entries[child_index - 1], replacement);
        self.nodes[child_page].entries.insert(0, separator);
        if !self.nodes[left_page].is_leaf() {
            let moved_child = self.nodes[left_page].children.pop().expect("internal sibling has child");
            self.nodes[child_page].children.insert(0, moved_child);
        }
    }

    fn borrow_from_next(&mut self, parent: usize, child_index: usize) {
        let child_page = self.nodes[parent].children[child_index];
        let right_page = self.nodes[parent].children[child_index + 1];
        let replacement = self.nodes[right_page].entries.remove(0);
        let separator = std::mem::replace(&mut self.nodes[parent].entries[child_index], replacement);
        self.nodes[child_page].entries.push(separator);
        if !self.nodes[right_page].is_leaf() {
            let moved_child = self.nodes[right_page].children.remove(0);
            self.nodes[child_page].children.push(moved_child);
        }
    }

    fn merge_children(&mut self, parent: usize, separator_index: usize) {
        let left_page = self.nodes[parent].children[separator_index];
        let right_page = self.nodes[parent].children.remove(separator_index + 1);
        let separator = self.nodes[parent].entries.remove(separator_index);
        let right = std::mem::take(&mut self.nodes[right_page]);
        let left = &mut self.nodes[left_page];
        left.entries.push(separator);
        left.entries.extend(right.entries);
        left.children.extend(right.children);
    }

    fn insert_non_full(&mut self, page: usize, key: Vec<u8>, value: Vec<u8>) -> Option<Vec<u8>> {
        let search = self.nodes[page]
            .entries
            .binary_search_by(|(candidate, _)| candidate.as_slice().cmp(key.as_slice()));
        match search {
            Ok(index) => Some(std::mem::replace(&mut self.nodes[page].entries[index].1, value)),
            Err(index) if self.nodes[page].is_leaf() => {
                self.nodes[page].entries.insert(index, (key, value));
                None
            }
            Err(index) => {
                let child = self.nodes[page].children[index];
                if self.nodes[child].entries.len() == self.max_keys {
                    self.split_child(page, index);
                    match key.as_slice().cmp(self.nodes[page].entries[index].0.as_slice()) {
                        std::cmp::Ordering::Equal => {
                            Some(std::mem::replace(&mut self.nodes[page].entries[index].1, value))
                        }
                        std::cmp::Ordering::Less => {
                            let left = self.nodes[page].children[index];
                            self.insert_non_full(left, key, value)
                        }
                        std::cmp::Ordering::Greater => {
                            let right = self.nodes[page].children[index + 1];
                            self.insert_non_full(right, key, value)
                        }
                    }
                } else {
                    self.insert_non_full(child, key, value)
                }
            }
        }
    }

    fn collect_entries(&self, page: usize, out: &mut Vec<(Vec<u8>, Vec<u8>)>) {
        let node = &self.nodes[page];
        if node.is_leaf() {
            out.extend(node.entries.iter().cloned());
            return;
        }
        for (index, entry) in node.entries.iter().enumerate() {
            self.collect_entries(node.children[index], out);
            out.push(entry.clone());
        }
        self.collect_entries(*node.children.last().expect("internal node has a child"), out);
    }

    fn collect_range(
        &self,
        page: usize,
        lower: Option<&[u8]>,
        upper: Option<&[u8]>,
        out: &mut Vec<(Vec<u8>, Vec<u8>)>,
    ) {
        let node = &self.nodes[page];
        for (index, entry) in node.entries.iter().enumerate() {
            if !node.is_leaf() {
                let previous_separator = index.checked_sub(1).map(|i| node.entries[i].0.as_slice());
                let lower_is_before_next = lower.is_none_or(|bound| bound < entry.0.as_slice());
                let upper_is_after_previous = upper.is_none_or(|bound| {
                    previous_separator.is_none_or(|separator| bound > separator)
                });
                if lower_is_before_next && upper_is_after_previous {
                    self.collect_range(node.children[index], lower, upper, out);
                }
            }
            if lower.is_none_or(|bound| entry.0.as_slice() >= bound)
                && upper.is_none_or(|bound| entry.0.as_slice() <= bound)
            {
                out.push(entry.clone());
            }
        }
        if !node.is_leaf() {
            let last_separator = &node.entries.last().expect("internal node has a separator").0;
            if upper.is_none_or(|bound| bound > last_separator.as_slice()) {
                self.collect_range(*node.children.last().expect("internal node has a child"), lower, upper, out);
            }
        }
    }
}
