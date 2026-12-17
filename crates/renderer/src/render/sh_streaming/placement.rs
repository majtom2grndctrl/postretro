//! An install's placement, resumable across drains: one placement open at a
//! time, its records (row headers, nodes, probe patches, sparse rows) taken
//! under the drain's placement limit, its journal kept until it completes.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)
//!
//! A placement reads the payload's headers, patches and offsets, never a tile
//! body. It first surveys what the cluster names (row headers, then the
//! nodes its patches name), checks the pools hold that demand, and makes room
//! when they do not (`pool_admission.rs`). Then it references and allocates
//! under its journal. Nothing reads a part-placed cluster: its request goes
//! to the stream only when placement completes. While it is open no other
//! install is placed, so the room it found, or is still making, goes to it.

use super::drain_limits::LimitedStep;
use super::install::StagedInstall;
use super::patches::{ChunkNodes, ChunkPatches, probe_patch_bytes};
use super::payload::SparseHeaderReader;
use super::placement_split::PlacementStep;
use super::pool_demand::PoolDemand;
use super::*;

/// Where a placement stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PlacePhase {
    /// Sparse row headers read, a row at a time.
    RowHeaders,
    /// The patches walked for the nodes they name.
    NodeSurvey,
    /// The pools checked against the survey's demand, room made if short.
    Fit,
    /// Each node referenced, its range allocated if nothing holds it.
    NodeRefs,
    /// The patches walked for each node's closure-local base.
    ClosureWalk,
    /// Nodes in global prefix order: the closure checked, live runs found.
    ClosureOrder,
    /// Each probe's word rewritten and referenced.
    Patches,
    /// Each sparse row referenced and allocated if nothing holds it.
    SparseRows,
    /// Checks over the whole placement, then its commit.
    Finish,
}

/// The one open placement.
#[derive(Debug)]
pub(super) struct OpenPlacement {
    pub(super) cluster_id: u32,
    /// The payload's length, which every drain's copy of it must match.
    pub(super) payload_len: usize,
    pub(super) has_dense_payload: bool,
    pub(super) phase: PlacePhase,
    pub(super) journal: InstallJournal,
    /// Room was short and the walk for it has begun: a retirement check is
    /// behind it.
    pub(super) walking: bool,
    /// It walked as mandatory work: the room it made is held for it until it
    /// is placed, leaves the hand-off, or stops being mandatory.
    pub(super) walked_mandatory: bool,
    // Survey.
    pub(super) block: usize,
    pub(super) reader: Option<SparseHeaderReader>,
    pub(super) seen_rows: BTreeSet<(u32, u32)>,
    pub(super) rows: Vec<(u32, ParsedSparseRow)>,
    pub(super) patch: usize,
    pub(super) last_node: Option<StoredNode>,
    pub(super) node_set: BTreeSet<StoredNode>,
    pub(super) node_order: Vec<StoredNode>,
    pub(super) demand: Option<PoolDemand>,
    // Allocation.
    pub(super) node: usize,
    pub(super) nodes: ChunkNodes,
    pub(super) closure_bases: BTreeMap<StoredNode, u32>,
    pub(super) closure_last: Option<(StoredNode, u32)>,
    pub(super) closure_order: Vec<(u32, StoredNode, u32)>,
    pub(super) expected_base: u32,
    pub(super) local_slots: Vec<SlotRun>,
    pub(super) patches: ChunkPatches,
    pub(super) patch_slot: Option<(StoredNode, PoolRange)>,
    pub(super) row: usize,
    pub(super) sparse_plan: Vec<SparseInstallPlan>,
}

/// How often placements threw work away (tests).
#[cfg(test)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct PlacementChurn {
    /// Allocation passes undone at the finish and begun again from the fit.
    pub(super) restarts: u64,
    /// Placements undone whole, survey and all.
    pub(super) abandons: u64,
}

/// What advancing a placement came to in one drain.
pub(super) enum PlaceAdvance {
    /// Its records are all taken and its checks passed.
    Staged(StagedInstall),
    /// A limit stopped it, or its room is still being made: next drain.
    Open,
}

impl PlacePhase {
    /// The split step a phase's records charge (`placement_split.rs`).
    fn split_step(self) -> PlacementStep {
        match self {
            Self::RowHeaders => PlacementStep::RowHeaders,
            Self::NodeSurvey => PlacementStep::NodeSurvey,
            Self::Fit => PlacementStep::Fit,
            Self::NodeRefs => PlacementStep::NodeRefs,
            Self::ClosureWalk => PlacementStep::ClosureWalk,
            Self::ClosureOrder => PlacementStep::ClosureOrder,
            Self::Patches => PlacementStep::Patches,
            Self::SparseRows => PlacementStep::SparseAllocate,
            Self::Finish => PlacementStep::Finish,
        }
    }
}

impl OpenPlacement {
    pub(super) fn new(prepared: &PreparedShCluster, has_dense_payload: bool) -> Self {
        Self {
            cluster_id: prepared.chunk.cluster_id,
            payload_len: prepared.chunk.bytes.len(),
            has_dense_payload,
            phase: PlacePhase::RowHeaders,
            journal: InstallJournal::default(),
            walking: false,
            walked_mandatory: false,
            block: 0,
            reader: None,
            seen_rows: BTreeSet::new(),
            rows: Vec::new(),
            patch: 0,
            last_node: None,
            node_set: BTreeSet::new(),
            node_order: Vec::new(),
            demand: None,
            node: 0,
            nodes: ChunkNodes::default(),
            closure_bases: BTreeMap::new(),
            closure_last: None,
            closure_order: Vec::new(),
            expected_base: 0,
            local_slots: Vec::new(),
            patches: ChunkPatches::default(),
            patch_slot: None,
            row: 0,
            sparse_plan: Vec::new(),
        }
    }

    /// Back to the fit check with nothing allocated, the survey kept: what a
    /// shortfall found at the end leaves (its journal already rolled back).
    pub(super) fn restart_allocation(&mut self) {
        self.phase = PlacePhase::Fit;
        self.node = 0;
        self.nodes = ChunkNodes::default();
        self.closure_bases.clear();
        self.closure_last = None;
        self.closure_order.clear();
        self.expected_base = 0;
        self.local_slots.clear();
        self.patches = ChunkPatches::default();
        self.patch_slot = None;
        self.patch = 0;
        self.row = 0;
        self.sparse_plan.clear();
    }
}

impl ShResidencyState {
    /// Take the open placement's records from where they stopped until a
    /// limit stops them, the fit check wants room made (the caller makes it),
    /// or they are all taken and the whole placement checks.
    pub(super) fn advance_placement(
        &mut self,
        open: &mut OpenPlacement,
        prepared: &PreparedShCluster,
    ) -> Result<PlaceAdvance, ShResidencyDrainError> {
        let cluster_id = open.cluster_id;
        if prepared.chunk.bytes.len() != open.payload_len {
            return Err(ShResidencyDrainError::InvalidBatch(format!(
                "cluster {cluster_id}'s payload changed while its placement was open"
            )));
        }
        loop {
            self.meter.placement.step(open.phase.split_step());
            let done = match open.phase {
                PlacePhase::RowHeaders => self.place_row_headers(open, prepared)?,
                PlacePhase::NodeSurvey => self.place_node_survey(open, prepared)?,
                PlacePhase::Fit => return Ok(PlaceAdvance::Open),
                PlacePhase::NodeRefs => self.place_node_refs(open)?,
                PlacePhase::ClosureWalk => self.place_closure_walk(open, prepared)?,
                PlacePhase::ClosureOrder => self.place_closure_order(open, prepared)?,
                PlacePhase::Patches => self.place_patches(open, prepared)?,
                PlacePhase::SparseRows => self.place_sparse_rows(open, prepared)?,
                PlacePhase::Finish => {
                    return self
                        .finish_placement_checks(open, prepared)
                        .map(PlaceAdvance::Staged);
                }
            };
            if !done {
                return Ok(PlaceAdvance::Open);
            }
            open.phase = match open.phase {
                PlacePhase::RowHeaders => PlacePhase::NodeSurvey,
                PlacePhase::NodeSurvey => PlacePhase::Fit,
                PlacePhase::Fit => PlacePhase::NodeRefs,
                PlacePhase::NodeRefs => PlacePhase::ClosureWalk,
                PlacePhase::ClosureWalk => PlacePhase::ClosureOrder,
                PlacePhase::ClosureOrder => PlacePhase::Patches,
                PlacePhase::Patches => PlacePhase::SparseRows,
                PlacePhase::SparseRows | PlacePhase::Finish => PlacePhase::Finish,
            };
        }
    }

    /// The survey's demand: what the fit check and the walk place.
    pub(super) fn survey_demand(
        &self,
        open: &mut OpenPlacement,
    ) -> Result<PoolDemand, ShResidencyDrainError> {
        if let Some(demand) = open.demand.take() {
            return Ok(demand);
        }
        let nodes = open
            .node_order
            .iter()
            .map(|node| {
                let layout = self.node_layouts.get(node).ok_or(malformed(
                    open.cluster_id,
                    "node lacks id-34 prefix metadata",
                ))?;
                Ok((*node, layout.tile_count))
            })
            .collect::<Result<Vec<_>, ShResidencyDrainError>>()?;
        Ok(PoolDemand::from_parts(
            nodes,
            open.rows.iter().map(|(section_id, row)| {
                (*section_id, row.row, row.entry_count, row.tile_f16_count)
            }),
        ))
    }

    fn place_row_headers(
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
            let reader = match open.reader.as_mut() {
                Some(reader) => reader,
                None => {
                    if !matches!(
                        block.section_id,
                        INDIRECT_DELTA_ID | DIRECT_DELTA_ID | ANIMATED_DIRECT_DELTA_ID
                    ) {
                        return Err(malformed(
                            cluster_id,
                            "chunk carries an unsupported sparse source",
                        ));
                    }
                    if !self.sparse_pools.contains_key(&block.section_id) {
                        return Err(malformed(
                            cluster_id,
                            "chunk carries an absent sparse source",
                        ));
                    }
                    open.reader
                        .insert(SparseHeaderReader::new(cluster_id, bytes)?)
                }
            };
            loop {
                if !self.budget.may_continue(LimitedStep::Placement) {
                    return Ok(false);
                }
                let Some(row) = reader.next(cluster_id, bytes)? else {
                    break;
                };
                self.budget.work.place_rows += 1;
                self.budget.record(LimitedStep::Placement);
                if !open.seen_rows.insert((block.section_id, row.row)) {
                    return Err(malformed(cluster_id, "chunk repeats a sparse row"));
                }
                open.rows.push((block.section_id, row));
            }
            open.reader = None;
            open.block += 1;
        }
        Ok(true)
    }

    fn place_node_survey(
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
                let node = self
                    .dense_node
                    .get(dense as usize)
                    .copied()
                    .flatten()
                    .ok_or(malformed(cluster_id, "patch names an invalid dense probe"))?;
                // A node covers a brick of probes, so consecutive patches
                // mostly repeat it.
                if open.last_node != Some(node) {
                    open.node_set.insert(node);
                    open.last_node = Some(node);
                }
                open.patch += 1;
                self.budget.work.place_patches += 1;
                self.budget.record(LimitedStep::Placement);
            }
        }
        open.node_order = std::mem::take(&mut open.node_set).into_iter().collect();
        open.patch = 0;
        Ok(true)
    }

    fn place_node_refs(&mut self, open: &mut OpenPlacement) -> Result<bool, ShResidencyDrainError> {
        let cluster_id = open.cluster_id;
        while open.node < open.node_order.len() {
            if !self.budget.may_continue(LimitedStep::Placement) {
                return Ok(false);
            }
            let node = open.node_order[open.node];
            let tile_count = self
                .node_layouts
                .get(&node)
                .ok_or(malformed(cluster_id, "node lacks id-34 prefix metadata"))?
                .tile_count;
            if self.journal_reference_node(&mut open.journal, node, tile_count)? {
                open.nodes.first_written.insert(node);
            }
            open.nodes.referenced.push(node);
            open.node += 1;
            self.meter.placement.count_node();
            self.budget.work.place_nodes += 1;
            self.budget.record(LimitedStep::Placement);
        }
        open.node = 0;
        Ok(true)
    }

    /// The checks over the whole placement: its tiles against the dense
    /// pool, its compose epochs, and the pools' room. Returns the staged
    /// install, its journal still the open placement's.
    fn finish_placement_checks(
        &mut self,
        open: &mut OpenPlacement,
        prepared: &PreparedShCluster,
    ) -> Result<StagedInstall, ShResidencyDrainError> {
        self.validate_staged_tiles(prepared, open.has_dense_payload, &open.local_slots)?;
        // A write waits for the following compose epoch. A cluster that
        // wrote nothing can still be sharing storage an earlier install
        // wrote, so it also waits for every install not yet promoted.
        let (written_indirect_epoch, written_direct_epoch) = required_compose_epochs(
            self.indirect_compose_epoch,
            self.direct_compose_epoch,
            self.direct_compose_required,
            !open.patches.first_written.is_empty(),
            open.sparse_plan.iter().map(|row| row.section_id),
        )?;
        let (pending_indirect_epoch, pending_direct_epoch) = self.highest_pending_epochs();
        // Fatal metadata, wire and address contracts must win over a
        // recoverable capacity verdict, so the pools' room is checked last.
        // Every range was checked against the larger of the pool and its
        // high-water above; with room confirmed here, each lies inside the
        // pool too.
        self.check_pool_room()?;
        Ok(StagedInstall {
            local_slots: std::mem::take(&mut open.local_slots),
            patches: std::mem::take(&mut open.patches),
            referenced_nodes: std::mem::take(&mut open.nodes.referenced),
            sparse_rows: open
                .rows
                .iter()
                .map(|(section_id, row)| (*section_id, row.row))
                .collect(),
            sparse_sections: open.sparse_plan.iter().map(|row| row.section_id).collect(),
            sparse_plan: std::mem::take(&mut open.sparse_plan),
            required_indirect_epoch: written_indirect_epoch.max(pending_indirect_epoch),
            required_direct_epoch: written_direct_epoch.max(pending_direct_epoch),
        })
    }

    /// Run a placement to its end, on whatever budget the state has: the
    /// whole-cluster path tests stage through, and a state without GPU
    /// pools, which has no room to run short of.
    #[cfg(test)]
    pub(super) fn place_whole(
        &mut self,
        open: &mut OpenPlacement,
        prepared: &PreparedShCluster,
    ) -> Result<StagedInstall, ShResidencyDrainError> {
        loop {
            match self.advance_placement(open, prepared)? {
                PlaceAdvance::Staged(staged) => return Ok(staged),
                PlaceAdvance::Open if open.phase == PlacePhase::Fit => {
                    open.phase = PlacePhase::NodeRefs;
                }
                PlaceAdvance::Open => {
                    return Err(ShResidencyDrainError::GpuCapacity {
                        reason: "a whole placement stopped at a drain limit",
                    });
                }
            }
        }
    }

    /// Undo an open placement whole: every reference and allocation it took.
    pub(super) fn abandon_placement(&mut self, open: OpenPlacement) {
        self.meter.placement.step(PlacementStep::Undo);
        #[cfg(test)]
        {
            self.placement_churn.abandons += 1;
        }
        self.roll_back(open.journal);
    }

    /// The open placement's cluster, if one is open.
    pub(super) fn open_placement_cluster(&self) -> Option<u32> {
        self.open_placement.as_ref().map(|open| open.cluster_id)
    }
}
