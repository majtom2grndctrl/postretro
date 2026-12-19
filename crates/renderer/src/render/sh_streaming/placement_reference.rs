//! The per-patch placement every drain ran before placement worked in runs,
//! kept as the equivalence tests' reference (`placement_run_tests.rs`): the
//! patches walked three times, each decoded again, a node set and a closure
//! map searched per change of node, and each probe word referenced, written
//! and journaled alone.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use super::drain_limits::LimitedStep;
use super::installed_probes::ProbeRuns;
use super::patches::probe_patch_bytes;
use super::placement::{OpenPlacement, PlacePhase};
use super::placement_split::PlacementStep;
use super::*;

/// What the per-patch placement keeps beyond the open placement's own.
#[derive(Debug, Default)]
pub(super) struct ReferencePlacement {
    seen_rows: BTreeSet<(u32, u32)>,
    last_node: Option<u32>,
    node_set: BTreeSet<u32>,
    closure_bases: BTreeMap<u32, u32>,
    closure_last: Option<(u32, u32)>,
    /// `(global base, node, closure base)` in global prefix order.
    closure_order: Vec<(u32, u32, u32)>,
    patch_slot: Option<(u32, PoolRange)>,
    probes: Vec<InstalledProbe>,
    first_written: Vec<u32>,
}

impl ReferencePlacement {
    /// Its closure walk follows the node references, so a restart walks it
    /// again.
    pub(super) fn restart_allocation(&mut self) {
        self.closure_bases.clear();
        self.closure_last = None;
        self.closure_order.clear();
        self.patch_slot = None;
        self.probes.clear();
        self.first_written.clear();
    }
}

/// The per-patch placement's phases: the survey, then the references, then
/// a second walk for the closure, then a third for the words.
pub(super) fn next_phase(phase: PlacePhase) -> PlacePhase {
    match phase {
        PlacePhase::RowHeaders => PlacePhase::Walk,
        PlacePhase::Walk => PlacePhase::Fit,
        PlacePhase::Fit => PlacePhase::NodeRefs,
        PlacePhase::NodeRefs => PlacePhase::ClosureWalk,
        PlacePhase::ClosureWalk => PlacePhase::ClosureOrder,
        PlacePhase::ClosureOrder => PlacePhase::Writes,
        PlacePhase::Writes => PlacePhase::SparseRows,
        PlacePhase::SparseRows | PlacePhase::Finish => PlacePhase::Finish,
    }
}

fn reference(open: &mut OpenPlacement) -> &mut ReferencePlacement {
    open.reference
        .as_mut()
        .expect("the reference places its own placements")
}

impl ShResidencyState {
    /// Row headers a row at a time, every row checked against a set.
    pub(super) fn reference_row_headers(
        &mut self,
        open: &mut OpenPlacement,
        prepared: &PreparedShCluster,
    ) -> Result<bool, ShResidencyDrainError> {
        let cluster_id = open.cluster_id;
        let blocks = &prepared.chunk.blocks;
        while open.block < blocks.len() {
            let block = &blocks[open.block];
            if block.kind != SPARSE_ROWS_BLOCK {
                open.block += 1;
                continue;
            }
            let bytes = prepared.chunk.block_bytes(block);
            if open.reader.is_none() {
                self.check_sparse_source(cluster_id, block.section_id)?;
                open.reader = Some(super::payload::SparseHeaderReader::new(cluster_id, bytes)?);
            }
            loop {
                if !self.budget.may_continue(LimitedStep::Placement) {
                    return Ok(false);
                }
                let reader = open.reader.as_mut().expect("opened above");
                let Some(row) = reader.next(cluster_id, bytes)? else {
                    break;
                };
                self.budget.work.place_rows += 1;
                self.budget.record(LimitedStep::Placement);
                if !reference(open)
                    .seen_rows
                    .insert((block.section_id, row.row))
                {
                    return Err(malformed(cluster_id, "chunk repeats a sparse row"));
                }
                open.rows.push((block.section_id, row));
            }
            open.reader = None;
            open.block += 1;
        }
        Ok(true)
    }

    /// The first patch walk: the nodes the patches name, into a set.
    pub(super) fn reference_node_survey(
        &mut self,
        open: &mut OpenPlacement,
        prepared: &PreparedShCluster,
    ) -> Result<bool, ShResidencyDrainError> {
        if open.has_dense_payload {
            let cluster_id = open.cluster_id;
            let bytes = probe_patch_bytes(cluster_id, &prepared.chunk)?;
            let patches = bytes.len() / 16;
            while open.patch < patches {
                if !self.budget.may_continue_cheap(LimitedStep::Placement) {
                    return Ok(false);
                }
                let offset = open.patch * 16;
                let dense =
                    u32_at(bytes, offset).ok_or(malformed(cluster_id, "truncated probe patch"))?;
                let node = self.reference_node_of(cluster_id, dense)?;
                // A node covers a brick of probes, so consecutive patches
                // mostly repeat it.
                let reference = reference(open);
                if reference.last_node != Some(node) {
                    reference.node_set.insert(node);
                    reference.last_node = Some(node);
                }
                open.patch += 1;
                self.budget.work.place_patches += 1;
                self.budget.record(LimitedStep::Placement);
            }
        }
        open.node_order = std::mem::take(&mut reference(open).node_set)
            .into_iter()
            .collect();
        open.patch = 0;
        Ok(true)
    }

    /// `dense`'s node ordinal, as the per-patch walks look it up.
    fn reference_node_of(&self, cluster_id: u32, dense: u32) -> Result<u32, ShResidencyDrainError> {
        match self.node_index.of_dense(dense) {
            super::node_index::NO_NODE => {
                Err(malformed(cluster_id, "patch names an invalid dense probe"))
            }
            super::node_index::NO_LAYOUT => {
                Err(malformed(cluster_id, "node lacks id-34 prefix metadata"))
            }
            node => Ok(node),
        }
    }

    /// The second patch walk: each node's closure-local base, then the
    /// nodes sorted into global prefix order.
    pub(super) fn reference_closure_walk(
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
            let node = self.reference_node_of(cluster_id, dense)?;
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
            let reference = reference(open);
            if reference.closure_last == Some((node, base)) {
                continue;
            }
            reference.closure_last = Some((node, base));
            let layout = self.node_index.layout(node);
            if base
                .checked_add(layout.tile_count)
                .is_none_or(|end| end > isolated.element_count)
            {
                return Err(malformed(
                    cluster_id,
                    "probe patch closure rank exceeds id-34 isolated atlas",
                ));
            }
            match reference.closure_bases.entry(node) {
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
        let mut order: Vec<(u32, u32, u32)> = std::mem::take(&mut reference(open).closure_bases)
            .into_iter()
            .map(|(node, base)| (self.node_index.layout(node).global_base_slot, node, base))
            .collect();
        order.sort_by_key(|&(global_base, _, _)| global_base);
        reference(open).closure_order = order;
        open.patch = 0;
        Ok(true)
    }

    /// The closure in prefix order, a node a record.
    pub(super) fn reference_closure_order(
        &mut self,
        open: &mut OpenPlacement,
        prepared: &PreparedShCluster,
    ) -> Result<bool, ShResidencyDrainError> {
        let cluster_id = open.cluster_id;
        let nodes = reference(open).closure_order.len();
        while open.node < nodes {
            if !self.budget.may_continue(LimitedStep::Placement) {
                return Ok(false);
            }
            let at = open.node;
            let (_, node, source_base) = reference(open).closure_order[at];
            open.node += 1;
            self.budget.work.place_nodes += 1;
            self.budget.record(LimitedStep::Placement);
            let layout = self.node_index.layout(node);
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
            let at = open
                .node_order
                .binary_search(&node)
                .expect("the closure's nodes are the survey's");
            if !open.nodes_first[at] {
                continue;
            }
            let live = self
                .node_slots
                .get(node)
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
        self.check_closure_covers_atlas(open, prepared)?;
        open.node = 0;
        Ok(true)
    }

    /// The third patch walk: each probe's word rewritten and referenced
    /// alone, then the first-written probes' rows found one by one.
    pub(super) fn reference_patches(
        &mut self,
        open: &mut OpenPlacement,
        prepared: &PreparedShCluster,
    ) -> Result<bool, ShResidencyDrainError> {
        let cluster_id = open.cluster_id;
        let bytes = probe_patch_bytes(cluster_id, &prepared.chunk)?;
        let patches = bytes.len() / 16;
        while open.patch < patches {
            if !self.budget.may_continue_cheap(LimitedStep::Placement) {
                return Ok(false);
            }
            let offset = open.patch * 16;
            open.patch += 1;
            self.budget.work.place_patches += 1;
            self.budget.record(LimitedStep::Placement);
            self.reference_one_patch(open, cluster_id, bytes, offset)?;
            self.meter.placement.count_patch_piece(1, true);
        }
        self.meter.placement.step(PlacementStep::PatchRows);
        let dense_rows = reference(open)
            .first_written
            .iter()
            .map(|&dense| self.affinity_row_for_dense(dense))
            .collect::<Result<Vec<_>, _>>()?;
        let rows = row_counts(dense_rows);
        self.meter.placement.count_affinity_rows(rows.len());
        self.journal_patch_rows(&mut open.journal, &rows)?;
        let probes = std::mem::take(&mut reference(open).probes);
        let words = std::mem::take(&mut reference(open).first_written);
        open.patches.probes = ProbeRuns::from_probes(probes);
        open.patches.reference_words = Some(words);
        Ok(true)
    }

    fn reference_one_patch(
        &mut self,
        open: &mut OpenPlacement,
        cluster_id: u32,
        bytes: &[u8],
        offset: usize,
    ) -> Result<(), ShResidencyDrainError> {
        let dense = u32_at(bytes, offset).ok_or(malformed(cluster_id, "truncated probe patch"))?;
        let word =
            u32_at(bytes, offset + 4).ok_or(malformed(cluster_id, "truncated probe word"))?;
        let mean_distance = u16::from_le_bytes([bytes[offset + 8], bytes[offset + 9]]);
        let mean_sq_distance = u16::from_le_bytes([bytes[offset + 10], bytes[offset + 11]]);
        let node = self.reference_node_of(cluster_id, dense)?;
        if word & super::node_index::PROBE_WORD_FLAGS != self.node_index.flags(node) {
            return Err(malformed(
                cluster_id,
                "probe patch flags disagree with retained id-34 node metadata",
            ));
        }
        let slot = match reference(open).patch_slot {
            Some((cached, slot)) if cached == node => slot,
            _ => {
                let slot = self
                    .node_slots
                    .get(node)
                    .ok_or(malformed(cluster_id, "stored node slot was not allocated"))?;
                reference(open).patch_slot = Some((node, slot));
                slot
            }
        };
        let local_slot = self
            .dense_node_local_slot
            .get(dense as usize)
            .copied()
            .flatten()
            .ok_or(malformed(
                cluster_id,
                "dense probe lacks a node-local stored rank",
            ))?;
        if word >> PROBE_INDIRECTION_SLOT_SHIFT < local_slot {
            return Err(malformed(
                cluster_id,
                "probe patch rank precedes its node-local stored rank",
            ));
        }
        if local_slot >= slot.len {
            return Err(malformed(
                cluster_id,
                "node-local stored rank exceeds live slot range",
            ));
        }
        let slot = slot
            .start
            .checked_add(local_slot)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let rewritten = rewrite_slot(word, slot)?;
        let moment = (mean_distance, mean_sq_distance);
        if self.journal_reference_word(&mut open.journal, dense, moment)? {
            self.journal_compose_word(&mut open.journal, dense, rewritten)?;
            reference(open).first_written.push(dense);
        } else {
            debug_assert_eq!(
                self.compose_words[dense as usize], rewritten,
                "a shared probe word follows its node's live slot"
            );
        }
        reference(open).probes.push(InstalledProbe {
            dense,
            mean_distance,
            mean_sq_distance,
        });
        Ok(())
    }
}
