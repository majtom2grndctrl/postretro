//! A placement's one walk over its probe patches: each record decoded and
//! checked once, gathered into runs of consecutive probes, with the nodes
//! they name and each node's closure base; then the closure checked against
//! the dense pool a node at a time in global prefix order.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use super::drain_limits::LimitedStep;
use super::node_index::{NO_LAYOUT, NO_NODE, PROBE_WORD_FLAGS};
use super::patches::probe_patch_bytes;
use super::placement::OpenPlacement;
use super::*;

/// Consecutive probe patches whose dense indices and node-local ranks both
/// step by one within one node and closure base: their words are one
/// arithmetic run once the node has a live slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PatchRun {
    /// The run's first patch in the chunk.
    pub(super) patch: u32,
    pub(super) dense: u32,
    pub(super) len: u32,
    /// Node ordinal (`node_index.rs`).
    pub(super) node: u32,
    /// The first probe's node-local stored rank.
    pub(super) local: u32,
}

/// A node of the closure in global prefix order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ClosureNode {
    pub(super) global_base: u32,
    pub(super) node: u32,
    /// Its closure-local base rank.
    pub(super) base: u32,
    /// Its place in `node_order`.
    pub(super) at: u32,
}

impl ShResidencyState {
    /// Walk the chunk's probe patches once, a patch a record: decode it,
    /// check its node, flags and rank, and extend the run it continues or
    /// start one. At its end, the nodes named come out ascending with their
    /// closure bases, checked one base each, and in global prefix order.
    pub(super) fn place_walk(
        &mut self,
        open: &mut OpenPlacement,
        prepared: &PreparedShCluster,
    ) -> Result<bool, ShResidencyDrainError> {
        #[cfg(test)]
        if open.reference.is_some() {
            return self.reference_node_survey(open, prepared);
        }
        if !open.has_dense_payload {
            return Ok(true);
        }
        let cluster_id = open.cluster_id;
        let bytes = probe_patch_bytes(cluster_id, &prepared.chunk)?;
        let isolated = super::install::isolated_atlas(&prepared.chunk, INDIRECT_BASE_ID)
            .ok_or(malformed(cluster_id, "chunk has no id-34 isolated atlas"))?
            .element_count;
        let patches = bytes.len() / 16;
        if open.patch == 0 {
            // Real chunks run about four probes to a run.
            open.runs.reserve(patches / 4 + 1);
            open.moments.reserve(patches);
        }
        let stamp = *open
            .walk_stamp
            .get_or_insert_with(|| self.walk_bases.begin());
        let index = &self.node_index;
        let local_slots = &self.dense_node_local_slot;
        let bases = &mut self.walk_bases;
        let mut run = open.walk_run.take();
        let mut last_pair = open.last_pair;
        // The budget is asked once per group of patches, as often as it
        // would read the clock record by record.
        let walked = (|| {
            while open.patch < patches {
                let room = u64::from(self.budget.place_patch_room());
                let group = self.budget.cheap_group(LimitedStep::Placement, room) as usize;
                if group == 0 {
                    return Ok(false);
                }
                let end = (open.patch + group).min(patches);
                let first = open.patch;
                for (at, patch) in (first..end).zip(bytes[first * 16..end * 16].as_chunks::<16>().0)
                {
                    // A patch record: dense index, word, then its id-34
                    // moment pair.
                    let dense = u32::from_le_bytes([patch[0], patch[1], patch[2], patch[3]]);
                    let word = u32::from_le_bytes([patch[4], patch[5], patch[6], patch[7]]);
                    let node = match index.of_dense(dense) {
                        NO_NODE => {
                            return Err(malformed(
                                cluster_id,
                                "patch names an invalid dense probe",
                            ));
                        }
                        NO_LAYOUT => {
                            return Err(malformed(cluster_id, "node lacks id-34 prefix metadata"));
                        }
                        node => node,
                    };
                    let Some(local) = local_slots.get(dense as usize).copied().flatten() else {
                        return Err(malformed(
                            cluster_id,
                            "dense probe lacks a node-local stored rank",
                        ));
                    };
                    if word & PROBE_WORD_FLAGS != index.flags(node) {
                        return Err(malformed(
                            cluster_id,
                            "probe patch flags disagree with retained id-34 node metadata",
                        ));
                    }
                    let Some(base) = (word >> PROBE_INDIRECTION_SLOT_SHIFT).checked_sub(local)
                    else {
                        return Err(malformed(
                            cluster_id,
                            "probe patch rank precedes node-local rank",
                        ));
                    };
                    open.moments.push((
                        u16::from_le_bytes([patch[8], patch[9]]),
                        u16::from_le_bytes([patch[10], patch[11]]),
                    ));
                    let pair = Some((node, base));
                    if let Some(current) = run.as_mut()
                        && last_pair == pair
                        && current.dense.wrapping_add(current.len) == dense
                        && current.local.wrapping_add(current.len) == local
                    {
                        current.len += 1;
                        continue;
                    }
                    // A repeat of the last patch's node and base was checked
                    // and recorded with it.
                    if last_pair != pair {
                        last_pair = pair;
                        if base
                            .checked_add(index.layout(node).tile_count)
                            .is_none_or(|end| end > isolated)
                        {
                            return Err(malformed(
                                cluster_id,
                                "probe patch closure rank exceeds id-34 isolated atlas",
                            ));
                        }
                        match bases.note(stamp, node, base) {
                            Some(true) => open.node_order.push(node),
                            Some(false) => {}
                            None => {
                                return Err(malformed(
                                    cluster_id,
                                    "one stored node has inconsistent closure-local ranks",
                                ));
                            }
                        }
                    }
                    open.runs.extend(run.replace(PatchRun {
                        patch: at as u32,
                        dense,
                        len: 1,
                        node,
                        local,
                    }));
                }
                let taken = (end - first) as u64;
                open.patch = end;
                self.budget.work.place_patches += taken;
                self.budget.record_many(LimitedStep::Placement, taken);
            }
            Ok(true)
        })();
        open.last_pair = last_pair;
        if !walked? {
            open.walk_run = run;
            return Ok(false);
        }
        open.runs.extend(run);
        self.finish_walk(open)?;
        open.patch = 0;
        Ok(true)
    }

    /// The walk's nodes, ascending, each with its closure base, and their
    /// order in the global prefix: sorts over the nodes, never the patches.
    fn finish_walk(&self, open: &mut OpenPlacement) -> Result<(), ShResidencyDrainError> {
        open.node_order.sort_unstable();
        open.closure.reserve(open.node_order.len());
        for (at, &node) in open.node_order.iter().enumerate() {
            open.closure.push(ClosureNode {
                global_base: self.node_index.layout(node).global_base_slot,
                node,
                base: self.walk_bases.base(node),
                at: at as u32,
            });
        }
        // Stable, from node order: equal bases keep it.
        open.closure.sort_by_key(|closure| closure.global_base);
        Ok(())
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
        #[cfg(test)]
        if open.reference.is_some() {
            return self.reference_closure_order(open, prepared);
        }
        let cluster_id = open.cluster_id;
        while open.node < open.closure.len() {
            if !self.budget.may_continue(LimitedStep::Placement) {
                return Ok(false);
            }
            let closure = open.closure[open.node];
            open.node += 1;
            self.budget.work.place_nodes += 1;
            self.budget.record(LimitedStep::Placement);
            let tile_count = self.node_index.layout(closure.node).tile_count;
            if closure.base != open.expected_base {
                return Err(malformed(
                    cluster_id,
                    "id-50 node closure is not globally prefix-ordered",
                ));
            }
            open.expected_base = open
                .expected_base
                .checked_add(tile_count)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
            // Every chunk carries its whole closure so its probe words can
            // be verified, but a node's tiles upload only with its first
            // writer.
            if !open.nodes_first[closure.at as usize] {
                continue;
            }
            let live = self
                .node_slots
                .get(closure.node)
                .ok_or(malformed(cluster_id, "stored node slot was not allocated"))?;
            if live.len != tile_count {
                return Err(malformed(cluster_id, "live node range has wrong length"));
            }
            if tile_count != 0 {
                open.local_slots.push(SlotRun {
                    local: closure.base,
                    live: live.start,
                    len: tile_count,
                });
            }
        }
        self.check_closure_covers_atlas(open, prepared)?;
        open.node = 0;
        Ok(true)
    }

    /// The closure ended exactly at the end of the chunk's id-34 atlas.
    pub(super) fn check_closure_covers_atlas(
        &self,
        open: &OpenPlacement,
        prepared: &PreparedShCluster,
    ) -> Result<(), ShResidencyDrainError> {
        let cluster_id = open.cluster_id;
        let isolated = super::install::isolated_atlas(&prepared.chunk, INDIRECT_BASE_ID)
            .ok_or(malformed(cluster_id, "chunk has no id-34 isolated atlas"))?;
        if open.expected_base != isolated.element_count {
            return Err(malformed(
                cluster_id,
                "id-50 isolated atlas contains slots outside the node closure",
            ));
        }
        Ok(())
    }
}
