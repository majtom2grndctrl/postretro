//! The level's stored nodes numbered once at load, in `StoredNode` order, so
//! placement and eviction reach a node's layout, live slot and references by
//! its number, with no map search.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use super::*;

/// A probe with no stored node.
pub(super) const NO_NODE: u32 = u32::MAX;
/// A probe whose node has no id-34 prefix metadata (a corrupt retained
/// table, never a canonical one).
pub(super) const NO_LAYOUT: u32 = u32::MAX - 1;
/// The flag bits of a node whose level or scale overflows its probe-word
/// field: no probe word carries them.
const NO_FLAGS: u32 = u32::MAX;
/// The probe word's flag bits: level, valid bit and scale.
pub(super) const PROBE_WORD_FLAGS: u32 = (1 << PROBE_INDIRECTION_SLOT_SHIFT) - 1;

/// Every stored node of the level by ordinal, ascending, and each dense
/// probe's node ordinal. Ordinal order is `StoredNode` order, so sorting
/// ordinals sorts nodes.
#[derive(Debug, Default)]
pub(super) struct NodeIndex {
    nodes: Vec<StoredNode>,
    layouts: Vec<StoredNodeLayout>,
    /// The low five bits each node's probe words carry.
    flags: Vec<u32>,
    /// Each dense probe's ordinal; [`NO_NODE`] or [`NO_LAYOUT`] otherwise.
    dense: Vec<u32>,
}

impl NodeIndex {
    /// Number the nodes `layouts` holds and map each probe of `dense_node`
    /// to its node's number. Consecutive probes mostly share a node, so the
    /// table is searched once per change of node.
    pub(super) fn new(
        dense_node: &[Option<StoredNode>],
        layouts: &NodeMap<StoredNodeLayout>,
        grid_dimensions: [u32; 3],
    ) -> Self {
        let mut entries: Vec<(StoredNode, StoredNodeLayout)> = layouts
            .iter()
            .map(|(node, layout)| (node, *layout))
            .collect();
        entries.sort_unstable_by_key(|&(node, _)| node);
        let mut ordinal_of = NodeMap::for_grid(grid_dimensions, dense_node.len());
        for (ordinal, &(node, _)) in entries.iter().enumerate() {
            ordinal_of.insert_or_update(node, ordinal as u32, |_| {});
        }
        let mut last: Option<(StoredNode, u32)> = None;
        let dense = dense_node
            .iter()
            .map(|node| {
                let Some(node) = *node else {
                    return NO_NODE;
                };
                match last {
                    Some((cached, ordinal)) if cached == node => ordinal,
                    _ => {
                        let ordinal = ordinal_of.get(&node).copied().unwrap_or(NO_LAYOUT);
                        last = Some((node, ordinal));
                        ordinal
                    }
                }
            })
            .collect();
        Self {
            flags: entries.iter().map(|(node, _)| node_flags(*node)).collect(),
            nodes: entries.iter().map(|&(node, _)| node).collect(),
            layouts: entries.into_iter().map(|(_, layout)| layout).collect(),
            dense,
        }
    }

    /// Stored nodes the level has.
    pub(super) fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Dense probe `dense`'s node ordinal: [`NO_NODE`] for a probe with no
    /// node or past the grid, [`NO_LAYOUT`] for a node with no layout.
    pub(super) fn of_dense(&self, dense: u32) -> u32 {
        self.dense.get(dense as usize).copied().unwrap_or(NO_NODE)
    }

    /// Every dense probe's ordinal, from dense index 0.
    pub(super) fn dense(&self) -> &[u32] {
        &self.dense
    }

    pub(super) fn layout(&self, ordinal: u32) -> StoredNodeLayout {
        self.layouts[ordinal as usize]
    }

    /// The flag bits every probe word of `ordinal` carries.
    pub(super) fn flags(&self, ordinal: u32) -> u32 {
        self.flags[ordinal as usize]
    }

    #[cfg(test)]
    pub(super) fn node(&self, ordinal: u32) -> StoredNode {
        self.nodes[ordinal as usize]
    }

    #[cfg(test)]
    pub(super) fn ordinal(&self, node: &StoredNode) -> u32 {
        self.nodes
            .binary_search(node)
            .map(|at| at as u32)
            .expect("a stored node of the level")
    }

    /// Make probe `dense`'s node lack its layout, as a corrupt retained
    /// table would (tests of fatal metadata errors).
    #[cfg(test)]
    pub(super) fn drop_layout_of(&mut self, dense: u32) {
        self.dense[dense as usize] = NO_LAYOUT;
    }
}

/// The low five bits of a probe word in `node`: valid bit, level and scale.
fn node_flags(node: StoredNode) -> u32 {
    let level = u32::from(node.level);
    let scale = u32::from(node.scale);
    if level > PROBE_INDIRECTION_LEVEL_MASK
        || scale > PROBE_INDIRECTION_SCALE_MASK >> PROBE_INDIRECTION_SCALE_SHIFT
    {
        return NO_FLAGS;
    }
    PROBE_INDIRECTION_VALID_BIT | level | (scale << PROBE_INDIRECTION_SCALE_SHIFT)
}

/// Each node's live dense range by ordinal, with the live slot total kept
/// as ranges come and go.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct NodeSlots {
    slots: Vec<Option<PoolRange>>,
    live: usize,
    live_slots: u64,
}

impl NodeSlots {
    pub(super) fn with_nodes(nodes: usize) -> Self {
        Self {
            slots: vec![None; nodes],
            live: 0,
            live_slots: 0,
        }
    }

    pub(super) fn get(&self, ordinal: u32) -> Option<PoolRange> {
        self.slots.get(ordinal as usize).copied().flatten()
    }

    pub(super) fn contains(&self, ordinal: u32) -> bool {
        self.get(ordinal).is_some()
    }

    /// Set `ordinal`'s range, returning the one it replaces.
    pub(super) fn insert(&mut self, ordinal: u32, range: PoolRange) -> Option<PoolRange> {
        let previous = self.slots[ordinal as usize].replace(range);
        self.forget(previous);
        self.live += 1;
        self.live_slots += u64::from(range.len);
        previous
    }

    pub(super) fn remove(&mut self, ordinal: u32) -> Option<PoolRange> {
        let previous = self.slots.get_mut(ordinal as usize)?.take();
        self.forget(previous);
        previous
    }

    fn forget(&mut self, range: Option<PoolRange>) {
        if let Some(range) = range {
            self.live -= 1;
            self.live_slots -= u64::from(range.len);
        }
    }

    /// Every node ordinal, holding a range or not: what a growth's walk
    /// covers.
    pub(super) fn ordinals(&self) -> u32 {
        u32::try_from(self.slots.len()).unwrap_or(u32::MAX)
    }

    /// Nodes holding a range.
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.live
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.live == 0
    }

    /// Dense slots the live ranges hold.
    pub(super) fn live_slots(&self) -> u64 {
        self.live_slots
    }

    /// Every live `(ordinal, range)`, ascending.
    #[cfg(test)]
    pub(super) fn iter(&self) -> impl Iterator<Item = (u32, PoolRange)> + '_ {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(ordinal, range)| range.map(|range| (ordinal as u32, range)))
    }
}

/// Each node's closure base as the open placement's walk found it, by
/// ordinal. An entry counts only under the walk's own stamp, so a new walk
/// starts with none set and nothing is ever cleared between walks.
#[derive(Debug, Default)]
pub(super) struct WalkBases {
    stamp: u32,
    /// `(stamp, base)` by ordinal.
    bases: Vec<(u32, u32)>,
}

impl WalkBases {
    pub(super) fn with_nodes(nodes: usize) -> Self {
        Self {
            stamp: 0,
            bases: vec![(0, 0); nodes],
        }
    }

    /// A new walk's stamp: no entry carries it yet.
    pub(super) fn begin(&mut self) -> u32 {
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            // Every stamp has been used: forget them all, once in 2^32 walks.
            self.bases.fill((0, 0));
            self.stamp = 1;
        }
        self.stamp
    }

    /// Record `node`'s base under `stamp`. `Some(true)` the first time the
    /// walk names the node, `Some(false)` when it names it again with the
    /// same base, `None` for a different base.
    pub(super) fn note(&mut self, stamp: u32, node: u32, base: u32) -> Option<bool> {
        let entry = &mut self.bases[node as usize];
        if entry.0 != stamp {
            *entry = (stamp, base);
            return Some(true);
        }
        (entry.1 == base).then_some(false)
    }

    /// `node`'s base under `stamp`, which the walk recorded.
    pub(super) fn base(&self, node: u32) -> u32 {
        self.bases[node as usize].1
    }
}

impl ShResidencyState {
    /// `node`'s live range (tests name nodes, not ordinals).
    #[cfg(test)]
    pub(super) fn node_slot(&self, node: &StoredNode) -> Option<PoolRange> {
        self.node_slots.get(self.node_index.ordinal(node))
    }

    /// `node`'s storage references (tests).
    #[cfg(test)]
    pub(super) fn node_refs(&self, node: &StoredNode) -> u32 {
        self.storage_refs.node_refs(self.node_index.ordinal(node))
    }

    /// Give `node` a live range, as a corrupt or hand-built state would
    /// (tests).
    #[cfg(test)]
    pub(super) fn set_node_slot(&mut self, node: StoredNode, range: PoolRange) {
        let ordinal = self.node_index.ordinal(&node);
        self.node_slots.insert(ordinal, range);
    }

    /// The nodes holding a live range, ascending (tests).
    #[cfg(test)]
    pub(super) fn live_nodes(&self) -> Vec<StoredNode> {
        self.node_slots
            .iter()
            .map(|(ordinal, _)| self.node_index.node(ordinal))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(x: u32, scale: u8, level: u8) -> StoredNode {
        StoredNode {
            brick_origin: [x, 0, 0],
            scale,
            level,
        }
    }

    // Ordinals follow `StoredNode` order whatever order the table yields;
    // each probe maps to its node's ordinal, a probe without one to none,
    // and a node the table lacks to no layout.
    #[test]
    fn ordinals_follow_node_order_and_probes_name_their_node() {
        let grid = [16, 4, 4];
        let mut layouts = NodeMap::for_grid(grid, 256);
        for (x, base) in [(3, 30), (0, 0), (1, 10)] {
            layouts.insert_or_update(
                node(x, 0, 0),
                StoredNodeLayout {
                    global_base_slot: base,
                    tile_count: 10,
                },
                |_| {},
            );
        }
        let dense = [
            Some(node(1, 0, 0)),
            Some(node(1, 0, 0)),
            None,
            Some(node(0, 0, 0)),
            Some(node(3, 0, 0)),
            Some(node(2, 0, 0)),
        ];
        let index = NodeIndex::new(&dense, &layouts, grid);
        assert_eq!(index.len(), 3);
        assert_eq!(index.dense(), [1, 1, NO_NODE, 0, 2, NO_LAYOUT]);
        assert_eq!(index.of_dense(99), NO_NODE);
        assert_eq!(index.layout(2).global_base_slot, 30);
        assert_eq!(index.node(1), node(1, 0, 0));
        assert_eq!(index.ordinal(&node(3, 0, 0)), 2);
        assert_eq!(index.flags(0), PROBE_INDIRECTION_VALID_BIT);
        assert_eq!(node_flags(node(0, 2, 3)), 0x4 | 3 | (2 << 3));
        assert_eq!(node_flags(node(0, 0, 4)), NO_FLAGS, "level past its field");
        assert_eq!(node_flags(node(0, 4, 0)), NO_FLAGS, "scale past its field");
    }

    // A walk's bases count only under its stamp: a later walk starts with
    // none, and a node named again must keep its base.
    #[test]
    fn walk_bases_hold_one_base_a_node_per_walk() {
        let mut bases = WalkBases::with_nodes(3);
        let first = bases.begin();
        assert_eq!(bases.note(first, 1, 10), Some(true));
        assert_eq!(bases.note(first, 1, 10), Some(false));
        assert_eq!(bases.note(first, 1, 11), None);
        assert_eq!(bases.base(1), 10);
        let second = bases.begin();
        assert_eq!(bases.note(second, 1, 11), Some(true));
        bases.stamp = u32::MAX;
        assert_eq!(bases.begin(), 1, "a wrapped stamp forgets every entry");
        assert_eq!(bases.note(1, 1, 12), Some(true));
    }

    // The live total follows inserts, replacements and removals.
    #[test]
    fn node_slots_keep_their_live_total() {
        let mut slots = NodeSlots::with_nodes(4);
        assert!(slots.is_empty());
        slots.insert(1, PoolRange { start: 0, len: 8 });
        slots.insert(3, PoolRange { start: 8, len: 4 });
        assert_eq!((slots.len(), slots.live_slots()), (2, 12));
        slots.insert(3, PoolRange { start: 8, len: 6 });
        assert_eq!((slots.len(), slots.live_slots()), (2, 14));
        assert_eq!(slots.remove(1), Some(PoolRange { start: 0, len: 8 }));
        assert_eq!(slots.remove(1), None);
        assert_eq!((slots.len(), slots.live_slots()), (1, 6));
        assert_eq!(
            slots.iter().collect::<Vec<_>>(),
            [(3, PoolRange { start: 8, len: 6 })]
        );
        assert_eq!(slots.remove(3), Some(PoolRange { start: 8, len: 6 }));
        assert!(slots.is_empty() && !slots.contains(3));
    }
}
