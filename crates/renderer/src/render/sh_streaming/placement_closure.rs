//! A placement's node closure: the stored nodes its probes name, walked a
//! probe patch at a time, then ordered and checked against the dense pool a
//! node at a time, under the drain's placement limit.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use super::drain_limits::LimitedStep;
use super::patches::probe_patch_bytes;
use super::placement::OpenPlacement;
use super::*;

impl ShResidencyState {
    /// Gather the stored-node closure the chunk's probes name, a probe patch
    /// at a time.
    pub(super) fn place_closure_walk(
        &mut self,
        open: &mut OpenPlacement,
        prepared: &PreparedShCluster,
    ) -> Result<bool, ShResidencyDrainError> {
        if !open.has_dense_payload {
            return Ok(true);
        }
        let cluster_id = open.cluster_id;
        let bytes = probe_patch_bytes(cluster_id, &prepared.chunk)?;
        let isolated = super::install::isolated_atlas(&prepared.chunk, INDIRECT_BASE_ID)
            .ok_or(malformed(cluster_id, "chunk has no id-34 isolated atlas"))?;
        let patches = bytes.len() / 16;
        while open.patch < patches {
            if !self.budget.may_continue_cheap(LimitedStep::Placement) {
                return Ok(false);
            }
            let offset = open.patch * 16;
            open.patch += 1;
            self.budget.work.place_patches += 1;
            self.budget.record(LimitedStep::Placement);
            let dense =
                u32_at(bytes, offset).ok_or(malformed(cluster_id, "truncated probe patch"))?;
            let word =
                u32_at(bytes, offset + 4).ok_or(malformed(cluster_id, "truncated probe word"))?;
            let node = self
                .dense_node
                .get(dense as usize)
                .copied()
                .flatten()
                .ok_or(malformed(cluster_id, "patch names an invalid dense probe"))?;
            let local = self
                .dense_node_local_slot
                .get(dense as usize)
                .copied()
                .flatten()
                .ok_or(malformed(
                    cluster_id,
                    "dense probe lacks a node-local stored rank",
                ))?;
            let rank = word >> PROBE_INDIRECTION_SLOT_SHIFT;
            let base = rank.checked_sub(local).ok_or(malformed(
                cluster_id,
                "probe patch rank precedes node-local rank",
            ))?;
            // A repeat of the previous patch's node and base was already
            // checked and recorded.
            if open.closure_last == Some((node, base)) {
                continue;
            }
            open.closure_last = Some((node, base));
            let layout = self
                .node_layouts
                .get(&node)
                .ok_or(malformed(cluster_id, "node lacks id-34 prefix metadata"))?;
            if base
                .checked_add(layout.tile_count)
                .is_none_or(|end| end > isolated.element_count)
            {
                return Err(malformed(
                    cluster_id,
                    "probe patch closure rank exceeds id-34 isolated atlas",
                ));
            }
            match open.closure_bases.entry(node) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(base);
                }
                std::collections::btree_map::Entry::Occupied(entry) if *entry.get() == base => {}
                std::collections::btree_map::Entry::Occupied(_) => {
                    return Err(malformed(
                        cluster_id,
                        "one stored node has inconsistent closure-local ranks",
                    ));
                }
            }
        }
        open.closure_order = std::mem::take(&mut open.closure_bases)
            .into_iter()
            .map(|(node, base)| {
                let global_base = self
                    .node_layouts
                    .get(&node)
                    .map_or(u32::MAX, |layout| layout.global_base_slot);
                (global_base, node, base)
            })
            .collect();
        open.closure_order
            .sort_by_key(|&(global_base, _, _)| global_base);
        open.patch = 0;
        Ok(true)
    }

    /// Translate the id-50 closure-relative stored-tile ranks into live node
    /// ranges. The closure must be one contiguous, globally-prefix-ordered
    /// run, and only nodes this install writes first upload tiles, because a
    /// live node already holds them.
    pub(super) fn place_closure_order(
        &mut self,
        open: &mut OpenPlacement,
        prepared: &PreparedShCluster,
    ) -> Result<bool, ShResidencyDrainError> {
        if !open.has_dense_payload {
            return Ok(true);
        }
        let cluster_id = open.cluster_id;
        while open.node < open.closure_order.len() {
            if !self.budget.may_continue(LimitedStep::Placement) {
                return Ok(false);
            }
            let (_, node, source_base) = open.closure_order[open.node];
            open.node += 1;
            self.budget.work.place_nodes += 1;
            self.budget.record(LimitedStep::Placement);
            let layout = self
                .node_layouts
                .get(&node)
                .ok_or(malformed(cluster_id, "node lacks id-34 prefix metadata"))?;
            if source_base != open.expected_base {
                return Err(malformed(
                    cluster_id,
                    "id-50 node closure is not globally prefix-ordered",
                ));
            }
            open.expected_base = open
                .expected_base
                .checked_add(layout.tile_count)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
            // Every chunk carries its whole closure so its probe words can
            // be verified, but a node's tiles upload only with its first
            // writer.
            if !open.nodes.first_written.contains(&node) {
                continue;
            }
            let live = self
                .node_slots
                .get(&node)
                .copied()
                .ok_or(malformed(cluster_id, "stored node slot was not allocated"))?;
            if live.len != layout.tile_count {
                return Err(malformed(cluster_id, "live node range has wrong length"));
            }
            if layout.tile_count != 0 {
                open.local_slots.push(SlotRun {
                    local: source_base,
                    live: live.start,
                    len: layout.tile_count,
                });
            }
        }
        let isolated = super::install::isolated_atlas(&prepared.chunk, INDIRECT_BASE_ID)
            .ok_or(malformed(cluster_id, "chunk has no id-34 isolated atlas"))?;
        if open.expected_base != isolated.element_count {
            return Err(malformed(
                cluster_id,
                "id-50 isolated atlas contains slots outside the node closure",
            ));
        }
        open.node = 0;
        Ok(true)
    }
}
