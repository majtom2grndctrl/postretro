//! An install's placement, resumable across drains: one placement open at a
//! time, its records (row headers, probe patches, nodes, sparse rows) taken
//! under the drain's placement limit, its journal kept until it completes.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)
//!
//! A placement reads the payload's headers, patches and offsets, never a tile
//! body. It first reads the row headers, then walks the probe patches once
//! (`placement_walk.rs`): each record decoded and checked a single time into
//! runs of consecutive probes, the nodes they name and each node's closure
//! base. It checks the pools hold that demand, and makes room when they do
//! not (`pool_admission.rs`). Then it references and allocates under its
//! journal, a node, then a run of probe words, then a sparse row at a time
//! (`placement_patches.rs`). Nothing reads a part-placed cluster: its request
//! goes to the stream only when placement completes. While it is open no
//! other install is placed, so the room it found, or is still making, goes
//! to it.

use super::drain_limits::LimitedStep;
use super::install::{InstallGpu, StagedInstall};
use super::patches::ChunkPatches;
use super::payload::{SparseHeaderReader, SparseRowHeader};
use super::placement_split::PlacementStep;
use super::placement_walk::{ClosureNode, PatchRun};
use super::pool_demand::PoolDemand;
use super::requests::WordRequest;
use super::*;

/// Where a placement stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PlacePhase {
    /// Sparse row headers read, a row at a time.
    RowHeaders,
    /// The probe patches walked once: runs, nodes and closure bases.
    Walk,
    /// The pools checked against the walk's demand, room made if short.
    Fit,
    /// Each node referenced, its range allocated if nothing holds it.
    NodeRefs,
    /// The per-patch reference's second patch walk, for closure bases
    /// (`placement_reference.rs`).
    #[cfg(test)]
    ClosureWalk,
    /// Nodes in global prefix order: the closure checked, live runs found.
    ClosureOrder,
    /// Each run of probe words referenced and, where first, written.
    Writes,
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
    /// Room was short and the walk for it has begun.
    pub(super) walking: bool,
    /// It walked as mandatory work: the room it made is held for it until it
    /// is placed, leaves the hand-off, or stops being mandatory.
    pub(super) walked_mandatory: bool,
    // Row headers.
    pub(super) block: usize,
    pub(super) reader: Option<SparseHeaderReader>,
    pub(super) rows_seen: RowsSeen,
    pub(super) rows: Vec<(u32, SparseRowHeader)>,
    // The patch walk.
    pub(super) patch: usize,
    pub(super) runs: Vec<PatchRun>,
    /// The run the walk was extending when a limit stopped it.
    pub(super) walk_run: Option<PatchRun>,
    /// Every patch's id-34 moment pair, in the chunk's order: the installed
    /// probes' once the writes are done.
    pub(super) moments: Vec<(u16, u16)>,
    /// The walk's stamp on the state's `walk_bases`, once it has begun.
    pub(super) walk_stamp: Option<u32>,
    /// `(node, closure base)` of the walk's last patch.
    pub(super) last_pair: Option<(u32, u32)>,
    /// The node ordinals the patches name: in first-named order during the
    /// walk, then ascending.
    pub(super) node_order: Vec<u32>,
    /// Those nodes in global prefix order.
    pub(super) closure: Vec<ClosureNode>,
    pub(super) demand: Option<PoolDemand>,
    // Allocation.
    pub(super) node: usize,
    /// Beside `node_order`: this install wrote the node first.
    pub(super) nodes_first: Vec<bool>,
    pub(super) expected_base: u32,
    pub(super) local_slots: Vec<SlotRun>,
    pub(super) run: usize,
    /// Probes of `runs[run]` already written.
    pub(super) run_offset: u32,
    pub(super) patches: ChunkPatches,
    pub(super) row: usize,
    pub(super) sparse_plan: Vec<SparseInstallPlan>,
    /// The per-patch reference's state when it places this cluster (tests).
    #[cfg(test)]
    pub(super) reference: Option<Box<super::placement_reference::ReferencePlacement>>,
}

/// How each family's rows are checked for repeats, across every block of
/// the family: a canonical chunk lists a family's rows ascending, so a
/// repeat is a row not above the last one; once a family's rows stop
/// ascending, it is checked against every row it named.
#[derive(Debug, Default)]
pub(super) struct RowsSeen {
    /// `(family, rows)`: the few families a chunk names.
    families: Vec<(u32, FamilyRows)>,
}

#[derive(Debug)]
enum FamilyRows {
    /// The family's highest row while its rows ascend.
    Ascending(u32),
    /// Every row the family named, once they stopped ascending.
    Named(BTreeSet<u32>),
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
    /// Its records are all taken and its checks passed. Boxed: one per
    /// cluster placed, against an `Open` every drain.
    Staged(Box<StagedInstall>),
    /// A limit stopped it, or its room is still being made: next drain.
    Open,
}

impl PlacePhase {
    /// The split step a phase's records charge (`placement_split.rs`).
    fn split_step(self) -> PlacementStep {
        match self {
            Self::RowHeaders => PlacementStep::RowHeaders,
            Self::Walk => PlacementStep::Walk,
            #[cfg(test)]
            Self::ClosureWalk => PlacementStep::Walk,
            Self::Fit => PlacementStep::Fit,
            Self::NodeRefs => PlacementStep::NodeRefs,
            Self::ClosureOrder => PlacementStep::ClosureOrder,
            Self::Writes => PlacementStep::Writes,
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
            rows_seen: RowsSeen::default(),
            rows: Vec::new(),
            patch: 0,
            runs: Vec::new(),
            walk_run: None,
            moments: Vec::new(),
            walk_stamp: None,
            last_pair: None,
            node_order: Vec::new(),
            closure: Vec::new(),
            demand: None,
            node: 0,
            nodes_first: Vec::new(),
            expected_base: 0,
            local_slots: Vec::new(),
            run: 0,
            run_offset: 0,
            patches: ChunkPatches::default(),
            row: 0,
            sparse_plan: Vec::new(),
            #[cfg(test)]
            reference: None,
        }
    }

    /// Room is being made for it as mandatory work, at the fit: the room
    /// is held for it until it places, leaves the hand-off or stops being
    /// mandatory, and then returns to the pool.
    pub(super) fn holds_mandatory_room(&self) -> bool {
        self.walked_mandatory && self.phase == PlacePhase::Fit
    }

    /// Back to the fit check with nothing allocated, the walk kept: what a
    /// shortfall found at the end leaves (its journal already rolled back).
    pub(super) fn restart_allocation(&mut self) {
        self.phase = PlacePhase::Fit;
        self.node = 0;
        self.nodes_first.clear();
        self.expected_base = 0;
        self.local_slots.clear();
        self.run = 0;
        self.run_offset = 0;
        // The walk's moment pairs went to the probes the writes gathered.
        let probes = std::mem::take(&mut self.patches).probes;
        if self.moments.is_empty() {
            self.moments = probes.take_moments();
        }
        self.row = 0;
        self.sparse_plan.clear();
        #[cfg(test)]
        if let Some(reference) = self.reference.as_mut() {
            reference.restart_allocation();
            self.patch = 0;
        }
    }

    /// The phase after `phase` once its records are all taken.
    fn next_phase(&self) -> PlacePhase {
        #[cfg(test)]
        if self.reference.is_some() {
            return super::placement_reference::next_phase(self.phase);
        }
        match self.phase {
            PlacePhase::RowHeaders => PlacePhase::Walk,
            PlacePhase::Walk => PlacePhase::Fit,
            PlacePhase::Fit => PlacePhase::NodeRefs,
            PlacePhase::NodeRefs => PlacePhase::ClosureOrder,
            #[cfg(test)]
            PlacePhase::ClosureWalk => PlacePhase::ClosureOrder,
            PlacePhase::ClosureOrder => PlacePhase::Writes,
            PlacePhase::Writes => PlacePhase::SparseRows,
            PlacePhase::SparseRows | PlacePhase::Finish => PlacePhase::Finish,
        }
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
        #[cfg(test)]
        if open.reference.is_none() && self.placement_reference {
            open.reference = Some(Box::default());
        }
        loop {
            self.meter.placement.step(open.phase.split_step());
            let done = match open.phase {
                PlacePhase::RowHeaders => self.place_row_headers(open, prepared)?,
                PlacePhase::Walk => self.place_walk(open, prepared)?,
                PlacePhase::Fit => return Ok(PlaceAdvance::Open),
                PlacePhase::NodeRefs => self.place_node_refs(open)?,
                #[cfg(test)]
                PlacePhase::ClosureWalk => self.reference_closure_walk(open, prepared)?,
                PlacePhase::ClosureOrder => self.place_closure_order(open, prepared)?,
                PlacePhase::Writes => self.place_writes(open, prepared)?,
                PlacePhase::SparseRows => self.place_sparse_rows(open)?,
                PlacePhase::Finish => {
                    return self
                        .finish_placement_checks(open, prepared)
                        .map(|staged| PlaceAdvance::Staged(Box::new(staged)));
                }
            };
            if !done {
                return Ok(PlaceAdvance::Open);
            }
            open.phase = open.next_phase();
        }
    }

    /// The walk's demand: what the fit check and the victim walk place.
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
            .map(|&node| (node, self.node_index.layout(node).tile_count))
            .collect();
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
        #[cfg(test)]
        if open.reference.is_some() {
            return self.reference_row_headers(open, prepared);
        }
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
                    self.check_sparse_source(cluster_id, block.section_id)?;
                    let reader = SparseHeaderReader::new(cluster_id, bytes)?;
                    open.rows.reserve(reader.row_count() as usize);
                    open.reader.insert(reader)
                }
            };
            loop {
                // A header is a cheap record: its entries are a few loads
                // each, so the clock is read every few records.
                if !self.budget.may_continue_cheap(LimitedStep::Placement) {
                    return Ok(false);
                }
                let Some(row) = reader.next(cluster_id, bytes)? else {
                    break;
                };
                self.budget.work.place_rows += 1;
                self.budget.record(LimitedStep::Placement);
                let (new, gathered) = open.rows_seen.admit(&open.rows, block.section_id, row.row);
                if gathered > 0 {
                    // The rows read so far, passed over once when a family
                    // stopped ascending: counted as row records.
                    self.budget.work.place_rows += gathered;
                    self.budget.record_many(LimitedStep::Placement, gathered);
                }
                if !new {
                    return Err(malformed(cluster_id, "chunk repeats a sparse row"));
                }
                open.rows.push((block.section_id, row));
            }
            open.reader = None;
            open.block += 1;
        }
        Ok(true)
    }

    /// A sparse block's family is one the level streams.
    pub(super) fn check_sparse_source(
        &self,
        cluster_id: u32,
        section_id: u32,
    ) -> Result<(), ShResidencyDrainError> {
        if !matches!(
            section_id,
            INDIRECT_DELTA_ID | DIRECT_DELTA_ID | ANIMATED_DIRECT_DELTA_ID
        ) {
            return Err(malformed(
                cluster_id,
                "chunk carries an unsupported sparse source",
            ));
        }
        if !self.sparse_pools.contains_key(&section_id) {
            return Err(malformed(
                cluster_id,
                "chunk carries an absent sparse source",
            ));
        }
        Ok(())
    }

    pub(super) fn place_node_refs(
        &mut self,
        open: &mut OpenPlacement,
    ) -> Result<bool, ShResidencyDrainError> {
        while open.node < open.node_order.len() {
            if !self.budget.may_continue(LimitedStep::Placement) {
                return Ok(false);
            }
            let node = open.node_order[open.node];
            let tile_count = self.node_index.layout(node).tile_count;
            let first = self.journal_reference_node(&mut open.journal, node, tile_count)?;
            open.nodes_first.push(first);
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
            open.patches.wrote_dense(),
            open.sparse_plan.iter().map(|row| row.section_id),
        )?;
        let (pending_indirect_epoch, pending_direct_epoch) = self.highest_pending_epochs();
        // Fatal metadata, wire and address contracts must win over a
        // recoverable capacity verdict, so the pools' room is checked last.
        // Every range was checked against the larger of the pool and its
        // high-water above; with room confirmed here, each lies inside the
        // pool too.
        self.check_pool_room(&open.journal)?;
        Ok(StagedInstall {
            local_slots: std::mem::take(&mut open.local_slots),
            patches: std::mem::take(&mut open.patches),
            referenced_nodes: std::mem::take(&mut open.node_order),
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
                PlaceAdvance::Staged(staged) => return Ok(*staged),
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

    /// Undo an open placement: every reference and allocation it took
    /// ([`Self::undo_journal`]).
    pub(super) fn abandon_placement(
        &mut self,
        open: OpenPlacement,
        gpu: Option<&mut InstallGpu<'_>>,
    ) -> Result<(), ShResidencyDrainError> {
        self.meter.placement.count_abandon();
        #[cfg(test)]
        {
            self.placement_churn.abandons += 1;
        }
        self.undo_journal(open.journal, gpu)
    }

    /// Undo `journal`: it joins the open undos, behind any still unwinding,
    /// and they unwind as far as the drain's placement limit allows
    /// ([`Self::continue_undos`]). Outside a drain the budget is unlimited,
    /// so the undo completes here.
    pub(super) fn undo_journal(
        &mut self,
        journal: InstallJournal,
        gpu: Option<&mut InstallGpu<'_>>,
    ) -> Result<(), ShResidencyDrainError> {
        if !journal.is_empty() {
            self.open_undos.push_back(journal);
        }
        self.continue_undos(gpu).map(|_| ())
    }

    /// Unwind the open undos, oldest first, a record at a time under the
    /// drain's placement limit (`roll_back_within`), metered as
    /// `install_placement`'s undo step. Storage an undo freed, because the
    /// residents it shared it with left while the placement was open, has
    /// its zeros and row clears sent here as one request, so they land
    /// before any later install that reuses it. A state without GPU pools
    /// stages nothing: its zeros stay recorded for the next capture. Returns
    /// whether every undo is done: until then no placement takes a record,
    /// so nothing references storage a part-undone journal still holds.
    pub(super) fn continue_undos(
        &mut self,
        gpu: Option<&mut InstallGpu<'_>>,
    ) -> Result<bool, ShResidencyDrainError> {
        if self.open_undos.is_empty() {
            return Ok(true);
        }
        let resume = self.meter.enter(ShDrainPhase::InstallPlacement);
        self.meter.placement.step(PlacementStep::Undo);
        let done = self.continue_undos_metered(gpu);
        self.meter.placement.step(PlacementStep::Other);
        self.meter.enter(resume);
        done
    }

    fn continue_undos_metered(
        &mut self,
        gpu: Option<&mut InstallGpu<'_>>,
    ) -> Result<bool, ShResidencyDrainError> {
        let mut request = WordRequest::default();
        let Some(gpu) = gpu else {
            let none = ProbeDepthTileReferences::default();
            let (done, freed) = self.unwind_undos(&mut request, &none)?;
            if freed && self.gpu.is_some() {
                // Its zeros and clears could not be sent ahead of a reuse.
                return Err(ShResidencyDrainError::GpuCapacity {
                    reason: "an undo freeing streamed storage requires device handles",
                });
            }
            return Ok(done);
        };
        let references = gpu.sh.depth_tiles.references();
        let (done, freed) = self.unwind_undos(&mut request, references)?;
        if !freed {
            return Ok(done);
        }
        let resume = self.meter.enter(ShDrainPhase::EvictionBookkeeping);
        let staged = self
            .stage_word_changes(&mut request, references)
            .and_then(|()| self.flush_mover_releases(&mut request, &mut gpu.sh.mover_channel));
        self.meter.enter(resume);
        let sent = self.send_words(
            gpu.device,
            gpu.queue,
            &gpu.sh.mover_channel,
            gpu.sh.depth_tiles.references(),
            request,
        );
        staged?;
        sent?;
        Ok(done)
    }

    /// Roll the open undos back, oldest first, until one stops at the
    /// limit. Returns whether all are done, and whether any freed storage.
    fn unwind_undos(
        &mut self,
        request: &mut WordRequest,
        references: &ProbeDepthTileReferences,
    ) -> Result<(bool, bool), ShResidencyDrainError> {
        let mut freed = false;
        while let Some(mut journal) = self.open_undos.pop_front() {
            let rolled = self.roll_back_within(&mut journal, request, references)?;
            freed |= rolled.freed;
            if !rolled.done {
                self.open_undos.push_front(journal);
                return Ok((false, freed));
            }
        }
        Ok((true, freed))
    }

    /// The open placement's cluster, if one is open.
    pub(super) fn open_placement_cluster(&self) -> Option<u32> {
        self.open_placement.as_ref().map(|open| open.cluster_id)
    }
}

impl RowsSeen {
    /// Whether `row` is new to `section_id`'s family, `rows` holding every
    /// row read so far, and how many of those rows it passed over. A family
    /// gathers its rows once, the first time they stop ascending, so a
    /// chunk's gathering is at most one pass over the rows read so far per
    /// family (three), which the caller counts as row records; every other
    /// row costs one comparison or one set insert.
    fn admit(&mut self, rows: &[(u32, SparseRowHeader)], section_id: u32, row: u32) -> (bool, u64) {
        let Some(at) = self
            .families
            .iter()
            .position(|(family, _)| *family == section_id)
        else {
            self.families.push((section_id, FamilyRows::Ascending(row)));
            return (true, 0);
        };
        let family = &mut self.families[at].1;
        match family {
            FamilyRows::Named(named) => (named.insert(row), 0),
            FamilyRows::Ascending(last) if row > *last => {
                *last = row;
                (true, 0)
            }
            FamilyRows::Ascending(_) => {
                // Out of order: from here the family checks every row.
                let mut named: BTreeSet<u32> = rows
                    .iter()
                    .filter(|(section, _)| *section == section_id)
                    .map(|(_, header)| header.row)
                    .collect();
                let new = named.insert(row);
                *family = FamilyRows::Named(named);
                (new, rows.len() as u64)
            }
        }
    }
}
