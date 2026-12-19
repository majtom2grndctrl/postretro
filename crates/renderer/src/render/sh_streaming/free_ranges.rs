//! A first-fit allocator's free ranges, indexed so first fit costs one
//! descent, not a scan of every free range below the fit.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)
//!
//! A treap keyed by each range's start, each node also holding the longest
//! range in its subtree. First fit (the lowest start with room) descends
//! once, preferring the left subtree whenever its longest range is enough,
//! so it returns what a scan in address order returns, in work that grows
//! with the tree's depth rather than with how fragmented the pool is.
//! Priorities hash the start, so equal operations build equal trees.

use std::fmt;

const NIL: u32 = u32::MAX;

#[derive(Debug, Clone, Copy)]
struct Node {
    start: u32,
    len: u32,
    /// The longest range in this node's subtree.
    max: u32,
    priority: u32,
    left: u32,
    right: u32,
}

/// Free ranges `(start, len)`, disjoint, in an arena.
#[derive(Clone)]
pub(super) struct FreeRanges {
    nodes: Vec<Node>,
    /// Arena slots no node uses.
    vacant: Vec<u32>,
    root: u32,
    count: usize,
}

impl Default for FreeRanges {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            vacant: Vec::new(),
            root: NIL,
            count: 0,
        }
    }
}

impl PartialEq for FreeRanges {
    fn eq(&self, other: &Self) -> bool {
        self.count == other.count && self.iter().eq(other.iter())
    }
}

impl Eq for FreeRanges {}

impl fmt::Debug for FreeRanges {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // A list of `(start, len)`: the free list as the allocator reads it.
        write!(f, "{:?}", self.iter().collect::<Vec<_>>())
    }
}

#[cfg(test)]
thread_local! {
    /// Tree nodes the index visited on this thread: what a placement check's
    /// work is counted in (tests).
    static VISITS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Nodes visited on this thread so far (tests).
#[cfg(test)]
pub(super) fn visits() -> u64 {
    VISITS.with(std::cell::Cell::get)
}

#[inline]
fn visit() {
    #[cfg(test)]
    VISITS.with(|visits| visits.set(visits.get() + 1));
}

/// A fixed mix of the start: the treap's priority.
fn priority(start: u32) -> u32 {
    let mut x = start.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^ (x >> 16)
}

impl FreeRanges {
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.count
    }

    fn max_of(&self, node: u32) -> u32 {
        if node == NIL {
            0
        } else {
            self.nodes[node as usize].max
        }
    }

    fn update(&mut self, node: u32) {
        let Node {
            len, left, right, ..
        } = self.nodes[node as usize];
        let max = len.max(self.max_of(left)).max(self.max_of(right));
        self.nodes[node as usize].max = max;
    }

    /// Split `tree` into keys below `key` and keys at or above it.
    fn split(&mut self, tree: u32, key: u32) -> (u32, u32) {
        if tree == NIL {
            return (NIL, NIL);
        }
        visit();
        let node = self.nodes[tree as usize];
        if node.start < key {
            let (less, more) = self.split(node.right, key);
            self.nodes[tree as usize].right = less;
            self.update(tree);
            (tree, more)
        } else {
            let (less, more) = self.split(node.left, key);
            self.nodes[tree as usize].left = more;
            self.update(tree);
            (less, tree)
        }
    }

    /// Join two trees, every key of `left` below every key of `right`.
    fn merge(&mut self, left: u32, right: u32) -> u32 {
        if left == NIL {
            return right;
        }
        if right == NIL {
            return left;
        }
        visit();
        if self.nodes[left as usize].priority >= self.nodes[right as usize].priority {
            let joined = self.merge(self.nodes[left as usize].right, right);
            self.nodes[left as usize].right = joined;
            self.update(left);
            left
        } else {
            let joined = self.merge(left, self.nodes[right as usize].left);
            self.nodes[right as usize].left = joined;
            self.update(right);
            right
        }
    }

    /// Add a range; no range may start at `start` already.
    pub(super) fn insert(&mut self, start: u32, len: u32) {
        let node = Node {
            start,
            len,
            max: len,
            priority: priority(start),
            left: NIL,
            right: NIL,
        };
        let index = match self.vacant.pop() {
            Some(index) => {
                self.nodes[index as usize] = node;
                index
            }
            None => {
                self.nodes.push(node);
                u32::try_from(self.nodes.len() - 1).expect("free ranges fit u32 indices")
            }
        };
        let (less, more) = self.split(self.root, start);
        debug_assert!(
            self.first_at_or_after_in(more, start)
                .is_none_or(|(next, _)| next != start),
            "a free range already starts at {start}"
        );
        let left = self.merge(less, index);
        self.root = self.merge(left, more);
        self.count += 1;
    }

    /// Remove the range starting at `start`, returning its length.
    pub(super) fn remove(&mut self, start: u32) -> Option<u32> {
        let (less, more) = self.split(self.root, start);
        let (found, rest) = self.pop_min(more);
        let removed = (found != NIL && self.nodes[found as usize].start == start)
            .then(|| self.nodes[found as usize].len);
        let more = if removed.is_some() {
            self.vacant.push(found);
            self.count -= 1;
            rest
        } else if found == NIL {
            rest
        } else {
            // Not ours: put the minimum back in front.
            self.nodes[found as usize].left = NIL;
            self.nodes[found as usize].right = NIL;
            self.update(found);
            self.merge(found, rest)
        };
        self.root = self.merge(less, more);
        removed
    }

    /// Detach the lowest key of `tree`: `(node, the rest)`.
    fn pop_min(&mut self, tree: u32) -> (u32, u32) {
        if tree == NIL {
            return (NIL, NIL);
        }
        visit();
        let left = self.nodes[tree as usize].left;
        if left == NIL {
            return (tree, self.nodes[tree as usize].right);
        }
        let (min, rest) = self.pop_min(left);
        self.nodes[tree as usize].left = rest;
        self.update(tree);
        (min, tree)
    }

    /// The lowest-starting range at least `len` long.
    pub(super) fn first_fit(&self, len: u32) -> Option<(u32, u32)> {
        let mut node = self.root;
        if self.max_of(node) < len {
            return None;
        }
        while node != NIL {
            visit();
            let Node {
                start,
                len: available,
                left,
                right,
                ..
            } = self.nodes[node as usize];
            if self.max_of(left) >= len {
                node = left;
            } else if available >= len {
                return Some((start, available));
            } else {
                node = right;
            }
        }
        None
    }

    /// The range with the highest start below `start`.
    pub(super) fn before(&self, start: u32) -> Option<(u32, u32)> {
        let mut node = self.root;
        let mut best = None;
        while node != NIL {
            visit();
            let current = self.nodes[node as usize];
            if current.start < start {
                best = Some((current.start, current.len));
                node = current.right;
            } else {
                node = current.left;
            }
        }
        best
    }

    /// The range with the lowest start at or above `start`.
    pub(super) fn at_or_after(&self, start: u32) -> Option<(u32, u32)> {
        self.first_at_or_after_in(self.root, start)
    }

    fn first_at_or_after_in(&self, mut node: u32, start: u32) -> Option<(u32, u32)> {
        let mut best = None;
        while node != NIL {
            visit();
            let current = self.nodes[node as usize];
            if current.start >= start {
                best = Some((current.start, current.len));
                node = current.left;
            } else {
                node = current.right;
            }
        }
        best
    }

    /// The highest-starting range.
    #[cfg(test)]
    pub(super) fn last(&self) -> Option<(u32, u32)> {
        let mut node = self.root;
        let mut last = None;
        while node != NIL {
            visit();
            let current = self.nodes[node as usize];
            last = Some((current.start, current.len));
            node = current.right;
        }
        last
    }

    /// Every range in address order.
    pub(super) fn iter(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        let mut stack = Vec::new();
        let mut node = self.root;
        std::iter::from_fn(move || {
            while node != NIL {
                stack.push(node);
                node = self.nodes[node as usize].left;
            }
            let top = stack.pop()?;
            let current = self.nodes[top as usize];
            node = current.right;
            Some((current.start, current.len))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn scan_first_fit(map: &BTreeMap<u32, u32>, len: u32) -> Option<(u32, u32)> {
        map.iter()
            .find_map(|(&start, &available)| (available >= len).then_some((start, available)))
    }

    // Every operation answers as a map scanned in address order does, over
    // a long deterministic mix of inserts, removes and queries.
    #[test]
    fn the_index_answers_as_an_address_ordered_scan() {
        let mut tree = FreeRanges::default();
        let mut map = BTreeMap::new();
        let mut seed = 0x2545_F491_u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        for _ in 0..20_000 {
            let start = next() % 4_096 * 8;
            match map.entry(start) {
                std::collections::btree_map::Entry::Occupied(entry) => {
                    assert_eq!(tree.remove(start), Some(entry.remove()));
                }
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let len = next() % 64 + 1;
                    tree.insert(start, len);
                    entry.insert(len);
                }
            }
            let probe = next() % 40_000;
            let len = next() % 70 + 1;
            assert_eq!(tree.first_fit(len), scan_first_fit(&map, len));
            assert_eq!(
                tree.before(probe),
                map.range(..probe).next_back().map(|(&s, &l)| (s, l))
            );
            assert_eq!(
                tree.at_or_after(probe),
                map.range(probe..).next().map(|(&s, &l)| (s, l))
            );
            assert_eq!(tree.last(), map.last_key_value().map(|(&s, &l)| (s, l)));
            assert_eq!(tree.len(), map.len());
        }
        assert!(
            tree.iter()
                .eq(map.iter().map(|(&start, &len)| (start, len)))
        );
        assert_eq!(tree.remove(1), None, "no range starts there");
    }

    // First fit visits a number of nodes that grows with the tree's depth,
    // not with how many ranges lie below the fit: on 4,096 and 16,384
    // fragments too short for the request, both stay near a few dozen.
    #[test]
    fn first_fit_work_follows_depth_not_fragments() {
        let visits_for = |fragments: u32| {
            let mut tree = FreeRanges::default();
            for index in 0..fragments {
                tree.insert(index * 4, 1);
            }
            tree.insert(fragments * 4, 64);
            let before = visits();
            assert_eq!(tree.first_fit(8), Some((fragments * 4, 64)));
            visits() - before
        };
        let small = visits_for(4_096);
        let large = visits_for(16_384);
        assert!(small <= 64 && large <= 64, "{small} {large}");
    }
}
