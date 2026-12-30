//! How many waiting rows a frame composes. Play composes every one. A set no
//! frame draws yet takes the rows that never composed a capped number a frame,
//! whole clusters in landing order. One just published with rows left takes
//! those the same way, the clusters the frame reads first, and at once whatever
//! was placed since.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

#[cfg(any(test, feature = "test-seams"))]
use super::compose_plan::ComposePass;
use super::*;
pub use postretro_level_format::sh_held_compose::HELD_ROW_PASSES_BESIDE;
use postretro_level_format::sh_held_compose::{RowPassRoom, ShDirectPasses, row_probes, run_rows};

/// Row-passes a held level composes in a frame that draws no world, whose GPU
/// is otherwise idle: about 6 ms at the same cost, inside a 60 Hz frame.
/// Provisional until measured.
pub const HELD_ROW_PASSES_LOADING: usize = 600;

/// Row-passes a held level may leave stale by its lights' weights and still be
/// swapped in: the frame that first draws it composes them, and one held
/// frame's share makes that an ordinary frame. Provisional until measured.
const SWAP_ROW_PASSES: usize = HELD_ROW_PASSES_BESIDE;

/// Which rows a frame of this set composes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ComposePhase {
    /// Frames draw the set: every waiting row composes at once.
    #[default]
    Playing,
    /// No frame draws the set: waiting rows compose under the held cap.
    Held,
    /// Published with rows left over. A row some probe samples composes at
    /// once; one that never composed waits past the commit frame (`drawn`).
    /// Then the rows of a cluster placed after `placed`, the last placement
    /// before the publish, compose at once as in play, and the rest under the
    /// cap until none is left.
    Entering { drawn: bool, placed: u64 },
}

/// A set's compose phase and the last planned frame's share of its rows.
#[derive(Debug, Default)]
pub(super) struct ComposePace {
    phase: ComposePhase,
    /// No frame composes this set: it is unpublished and nothing has said
    /// what its rows compose from.
    unframed: bool,
    /// The last recorded compose failed, and may again every frame.
    refused: bool,
    /// The last frame that recorded a compose took every waiting row.
    none_left: bool,
    /// Rows waiting when the last frame planned, for `deferred` to clear.
    waiting: Vec<u32>,
    /// Those the frame left waiting.
    deferred: RowBitSet,
    /// Rows the frame took, and the node writers that go with them.
    taken: Vec<u32>,
    is_taken: RowBitSet,
    /// Landed clusters awaiting promotion, by placement serial.
    arrivals: Vec<Arrival>,
    /// Scratch: rows an arrival lists already.
    listed: RowBitSet,
    /// The last held frame left a sampled row waiting.
    sampled_left: bool,
    /// What a held frame has left once every waiting row is taken; `None` with
    /// one still waiting.
    spare_room: Option<RowPassRoom>,
    first_time_row_passes: usize,
    residency_row_passes: usize,
    /// Compose passes that fail to encode (tests).
    #[cfg(any(test, feature = "test-seams"))]
    failing: Vec<ComposePass>,
    /// Lights' weights leave more rows stale than a swap takes (tests).
    #[cfg(feature = "test-seams")]
    too_stale: bool,
}

/// A landed cluster on its way through compose.
#[derive(Debug)]
struct Arrival {
    serial: u64,
    cluster_id: u32,
    /// Every row its tiles compose in, scaled-node writers included, each
    /// once. Listed once: a cluster's probes cross a row many times over.
    rows: Vec<u32>,
    /// None before this waited when the last frame planned.
    composed: usize,
}

impl ComposePace {
    pub(super) fn with_row_capacity(rows: usize) -> Self {
        Self {
            deferred: RowBitSet::with_row_capacity(rows),
            is_taken: RowBitSet::with_row_capacity(rows),
            listed: RowBitSet::with_row_capacity(rows),
            ..Self::default()
        }
    }

    pub(super) fn is_held(&self) -> bool {
        self.phase == ComposePhase::Held
    }

    /// Rows this frame leaves waiting; `None` in play, which leaves none.
    pub(super) fn deferred(&self) -> Option<&RowBitSet> {
        (self.phase != ComposePhase::Playing).then_some(&self.deferred)
    }

    /// This frame takes `row` if it waits.
    pub(super) fn takes(&self, row: u32) -> bool {
        self.deferred().is_none_or(|rows| !rows.contains(&row))
    }

    /// First-time row-passes the last planned frame took under its cap. Zero in
    /// play, which has none.
    pub(super) fn first_time_row_passes(&self) -> usize {
        self.first_time_row_passes
    }

    /// Rows the last planned frame left waiting.
    pub(super) fn rows_left(&self) -> usize {
        let left = self.waiting.iter();
        left.filter(|row| self.deferred.contains(row)).count()
    }

    /// Row-passes the last planned frame took for changed storage, rather
    /// than for a light's or mover's state.
    pub(super) fn residency_row_passes(&self) -> usize {
        self.residency_row_passes
    }

    /// A level published with rows left over plays once a frame has taken the
    /// last of them and its compose held: in play, a cluster turns sampleable
    /// by its compose epoch alone.
    pub(super) fn begin_planning(&mut self) {
        let entered = matches!(self.phase, ComposePhase::Entering { drawn: true, .. });
        if entered && self.none_left && !self.refused {
            self.phase = ComposePhase::Playing;
        }
        self.refused = false;
        self.residency_row_passes = 0;
    }

    pub(super) fn count_residency_rows(&mut self, row_passes: usize) {
        self.residency_row_passes += row_passes;
    }

    /// A recorded compose failed: no cluster turns sampleable by it.
    pub(super) fn refuse(&mut self) {
        self.refused = true;
    }
}

impl ShResidencyState {
    /// The set was built, or left play: no frame composes it until
    /// [`Self::frame_held`].
    pub(in crate::render) fn hold_compose(&mut self) {
        self.compose_pace.phase = ComposePhase::Held;
        self.compose_pace.unframed = true;
    }

    /// Frames compose the held set from here on.
    pub(in crate::render) fn frame_held(&mut self) {
        self.compose_pace.unframed = false;
    }

    /// Frames draw the set from here on. One nothing was ever handed to has
    /// no row left over, and plays at once.
    pub(in crate::render) fn enter_play(&mut self) {
        self.compose_pace.unframed = false;
        self.compose_pace.phase = if self.generation_has_reset {
            ComposePhase::Entering {
                drawn: false,
                placed: self.install_serial,
            }
        } else {
            ComposePhase::Playing
        };
    }

    /// Row-passes the set's last frame composed for changed storage.
    pub(in crate::render) fn residency_row_passes(&self) -> usize {
        self.compose_pace.residency_row_passes()
    }

    /// The held set's sampled rows are behind their storage: more of them
    /// changed than a frame's cap took, or the last compose failed.
    pub(super) fn held_rows_behind(&self) -> bool {
        let pace = &self.compose_pace;
        pace.is_held() && (pace.sampled_left || pace.refused)
    }

    /// Choose the waiting rows this frame composes, leaving the rest in the
    /// pace's `deferred`. `held_cap` bounds a held set's; `records` false takes
    /// none. `gated` is every row the frame may sample, none for a held set.
    pub(super) fn pace_waiting_rows(
        &mut self,
        records: bool,
        held_cap: usize,
        gated: &[u32],
    ) -> Result<(), ShResidencyDrainError> {
        let mut pace = std::mem::take(&mut self.compose_pace);
        let paced = self.pace_rows(&mut pace, records, held_cap, gated);
        self.compose_pace = pace;
        paced
    }

    fn pace_rows(
        &self,
        pace: &mut ComposePace,
        records: bool,
        held_cap: usize,
        gated: &[u32],
    ) -> Result<(), ShResidencyDrainError> {
        pace.first_time_row_passes = 0;
        pace.none_left = false;
        pace.sampled_left = false;
        pace.spare_room = None;
        for row in pace.waiting.drain(..) {
            pace.deferred.remove(&row);
        }
        for row in pace.taken.drain(..) {
            pace.is_taken.remove(&row);
        }
        if pace.phase == ComposePhase::Playing {
            pace.arrivals.clear();
            return Ok(());
        }
        self.list_waiting_rows(&mut pace.waiting);
        for &row in &pace.waiting {
            pace.deferred.insert(row);
        }
        self.follow_arrivals(pace)?;
        if !records {
            return Ok(());
        }
        let mut room = RowPassRoom::new(match pace.phase {
            ComposePhase::Held => held_cap,
            ComposePhase::Entering { drawn: true, .. } => HELD_ROW_PASSES_BESIDE,
            _ => 0,
        });
        // A sampled row goes first. A frame that draws the set takes every
        // one, whatever the cap, for it samples them.
        for at in 0..pace.waiting.len() {
            let row = pace.waiting[at];
            if !pace.deferred.contains(&row) || !self.row_is_sampled(row)? {
                continue;
            }
            let cost = self.waiting_group_cost(pace, row)?;
            if pace.is_held() && !room.take(cost) {
                pace.sampled_left = true;
                return Ok(());
            }
            self.take_group(pace, row)?;
        }
        if let ComposePhase::Entering { drawn, placed } = pace.phase {
            if drawn {
                self.take_rows_placed_after(pace, placed)?;
            }
            pace.phase = ComposePhase::Entering {
                drawn: true,
                placed,
            };
        }
        self.take_first_time_rows(pace, &mut room, gated)?;
        pace.none_left = pace.rows_left() == 0;
        if pace.is_held() && pace.none_left {
            pace.spare_room = Some(room);
        }
        Ok(())
    }

    /// Bring the planner up to the lights' weights, which stales the rows of
    /// each light whose weight moved.
    pub(in crate::render) fn observe_light_weights(
        &mut self,
        static_weights: &[f32],
        animated_states: &[PromotedBakedLightState],
    ) {
        self.fill_compose_animated_weights(animated_states);
        self.compose_planner.settle_reweighed_rows();
        self.compose_planner.observe_weights(
            &self.direct_light_rows,
            static_weights,
            &self.compose_animated_weights,
        );
    }

    /// With every waiting row taken, a held frame spends what is left of its
    /// cap on the rows stale by a light's weight.
    pub(super) fn take_reweighed_rows(&mut self) {
        if let Some(mut room) = self.compose_pace.spare_room.take() {
            self.compose_planner
                .take_reweighed_rows(self.compose_pace.deferred(), &mut room);
        }
    }

    /// Whether the rows a light's weight left stale fit the frame that first
    /// draws the set ([`SWAP_ROW_PASSES`]).
    pub(in crate::render) fn reweighed_rows_fit_a_swap(&self) -> bool {
        #[cfg(feature = "test-seams")]
        if self.compose_pace.too_stale {
            return false;
        }
        self.compose_planner.reweighed_rows_fit(SWAP_ROW_PASSES)
    }

    #[cfg(feature = "test-seams")]
    pub(in crate::render) fn set_too_stale_for_a_swap(&mut self, too_stale: bool) {
        self.compose_pace.too_stale = too_stale;
    }

    /// Bring the arrivals up to date with what landed, promoted or left, and
    /// find how far each has composed.
    fn follow_arrivals(&self, pace: &mut ComposePace) -> Result<(), ShResidencyDrainError> {
        pace.arrivals.retain(|arrival| {
            let installed = self.installed.get(&arrival.cluster_id);
            self.pending_promotion.contains(&arrival.cluster_id)
                && installed.is_some_and(|installed| installed.serial == arrival.serial)
        });
        for &cluster_id in &self.pending_promotion {
            let Some(installed) = self.installed.get(&cluster_id) else {
                continue;
            };
            let serial = installed.serial;
            let Err(at) = pace.arrivals.binary_search_by_key(&serial, |of| of.serial) else {
                continue;
            };
            let mut rows = Vec::new();
            let listed = self.list_cluster_rows(installed, &mut pace.listed, &mut rows);
            for row in &rows {
                pace.listed.remove(row);
            }
            listed?;
            let arrival = Arrival {
                serial,
                cluster_id,
                rows,
                composed: 0,
            };
            pace.arrivals.insert(at, arrival);
        }
        for arrival in &mut pace.arrivals {
            let done = arrival.rows.iter();
            let done = done.take_while(|row| !pace.deferred.contains(row));
            arrival.composed = done.count();
        }
        Ok(())
    }

    /// `installed`'s rows and their scaled-node writers, each once, noted in
    /// `listed`.
    fn list_cluster_rows(
        &self,
        installed: &InstalledCluster,
        listed: &mut RowBitSet,
        rows: &mut Vec<u32>,
    ) -> Result<(), ShResidencyDrainError> {
        for row in self.cluster_rows(installed) {
            if !listed.insert(row) {
                continue;
            }
            rows.push(row);
            if let Some(writer) = self.sample_region_index.writer_row(row)?
                && listed.insert(writer)
            {
                rows.push(writer);
            }
        }
        Ok(())
    }

    /// Every waiting row of the clusters placed after `placed`, whatever the cap.
    fn take_rows_placed_after(
        &self,
        pace: &mut ComposePace,
        placed: u64,
    ) -> Result<(), ShResidencyDrainError> {
        let first = pace.arrivals.partition_point(|of| of.serial <= placed);
        for at in first..pace.arrivals.len() {
            for next in pace.arrivals[at].composed..pace.arrivals[at].rows.len() {
                let row = pace.arrivals[at].rows[next];
                if pace.deferred.contains(&row) {
                    self.take_group(pace, row)?;
                }
            }
        }
        Ok(())
    }

    /// Cluster by cluster, so a frame's share finishes clusters: those with a
    /// row in `gated`, then the rest, each in landing order. Then any row no
    /// landed cluster names.
    fn take_first_time_rows(
        &self,
        pace: &mut ComposePace,
        room: &mut RowPassRoom,
        gated: &[u32],
    ) -> Result<(), ShResidencyDrainError> {
        if room.is_spent() || pace.waiting.is_empty() {
            return Ok(());
        }
        if !gated.is_empty() {
            for &row in gated {
                pace.listed.insert(row);
            }
            let taken = self.take_listed_arrivals(pace, room);
            for row in gated {
                pace.listed.remove(row);
            }
            if !taken? {
                return Ok(());
            }
        }
        for at in 0..pace.arrivals.len() {
            if !self.take_arrival(pace, room, at)? {
                return Ok(());
            }
        }
        for at in 0..pace.waiting.len() {
            let row = pace.waiting[at];
            if !self.take_first_time(pace, room, row)? {
                return Ok(());
            }
        }
        Ok(())
    }

    /// The clusters with a row in the pace's `listed`. Returns false once the
    /// frame's room is spent.
    fn take_listed_arrivals(
        &self,
        pace: &mut ComposePace,
        room: &mut RowPassRoom,
    ) -> Result<bool, ShResidencyDrainError> {
        for at in 0..pace.arrivals.len() {
            let mut rows = pace.arrivals[at].rows.iter();
            if rows.any(|row| pace.listed.contains(row)) && !self.take_arrival(pace, room, at)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Returns false once the frame's room is spent.
    fn take_arrival(
        &self,
        pace: &mut ComposePace,
        room: &mut RowPassRoom,
        at: usize,
    ) -> Result<bool, ShResidencyDrainError> {
        for next in pace.arrivals[at].composed..pace.arrivals[at].rows.len() {
            let row = pace.arrivals[at].rows[next];
            if !self.take_first_time(pace, room, row)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Returns false once the frame's room is spent.
    fn take_first_time(
        &self,
        pace: &mut ComposePace,
        room: &mut RowPassRoom,
        row: u32,
    ) -> Result<bool, ShResidencyDrainError> {
        let cost = self.waiting_group_cost(pace, row)?;
        if cost == 0 {
            return Ok(true);
        }
        if !room.take(cost) {
            return Ok(false);
        }
        pace.first_time_row_passes += cost;
        self.take_group(pace, row)?;
        Ok(true)
    }

    /// What taking a waiting `row` adds to the frame, in row-passes: its own,
    /// and those of the scaled-node writer that composes its stored tile
    /// again, unless the frame has the writer already.
    fn waiting_group_cost(
        &self,
        pace: &ComposePace,
        row: u32,
    ) -> Result<usize, ShResidencyDrainError> {
        if !pace.deferred.contains(&row) {
            return Ok(0);
        }
        let writer = self.sample_region_index.writer_row(row)?;
        let writer = writer.filter(|writer| *writer != row && !pace.is_taken.contains(writer));
        let row_passes = |row| self.row_passes(row);
        Ok(row_passes(row) + writer.map_or(0, row_passes))
    }

    fn take_group(&self, pace: &mut ComposePace, row: u32) -> Result<(), ShResidencyDrainError> {
        let writer = self.sample_region_index.writer_row(row)?;
        for row in std::iter::once(row).chain(writer) {
            pace.deferred.remove(&row);
            if pace.is_taken.insert(row) {
                pace.taken.push(row);
            }
        }
        Ok(())
    }

    /// The compose passes `row` is resident in.
    fn row_passes(&self, row: u32) -> usize {
        let passes = ShDirectPasses {
            direct: self.direct_compose_required,
            animated: self.animated_direct_compose_required,
        };
        passes.row_passes(
            self.indirect_resident_rows.contains(&row),
            self.direct_compose_resident(row),
        )
    }

    /// Every resident row whose storage changed since it last composed, or
    /// whose compose never finished: ascending.
    fn list_waiting_rows(&self, rows: &mut Vec<u32>) {
        let dirty = self
            .indirect_dirty_rows
            .iter()
            .chain(&self.direct_promotion_dirty_rows)
            .chain(&self.direct_animated_dirty_rows);
        let resident = |row: &u32| self.row_passes(*row) > 0;
        rows.clear();
        rows.extend(dirty.copied().filter(resident));
        rows.extend(self.compose_planner.pending_rows());
        rows.sort_unstable();
        rows.dedup();
    }

    /// Some probe that reads a tile `row` composes is sampled.
    fn row_is_sampled(&self, row: u32) -> Result<bool, ShResidencyDrainError> {
        let grid = self.grid_dimensions;
        let sampled =
            |row: u32| row_probes(grid, row).any(|dense| self.sampled_words[dense as usize] != 0);
        if sampled(row) {
            return Ok(true);
        }
        // A scaled node's writer composes the tiles of every brick under it.
        if self.sample_region_index.writer_row(row)? != Some(row) {
            return Ok(false);
        }
        let node = row_probes(grid, row)
            .map(|dense| self.node_index.of_dense(dense))
            .filter(|&ordinal| (ordinal as usize) < self.node_index.len())
            .map(|ordinal| self.node_index.node(ordinal))
            .find(|node| node.scale > 0);
        let Some(node) = node else {
            return Ok(false);
        };
        let [across, up, deep] = grid.map(|dimension| dimension.div_ceil(4));
        let span = 1u32 << node.scale;
        let [x, y, z] = node.brick_origin;
        Ok((z..(z + span).min(deep)).any(|z| {
            (y..(y + span).min(up))
                .any(|y| (x..(x + span).min(across)).any(|x| sampled(x + across * (y + up * z))))
        }))
    }

    /// The affinity rows `installed`'s probes and sparse rows lie in. A row
    /// repeats.
    fn cluster_rows<'a>(
        &'a self,
        installed: &'a InstalledCluster,
    ) -> impl Iterator<Item = u32> + 'a {
        let grid = self.grid_dimensions;
        let probes = installed.probes.spans();
        probes
            .flat_map(move |(start, len)| run_rows(grid, start, len))
            .chain(installed.sparse_rows.iter().map(|&(_, row)| row))
            .inspect(|_| self.charge_row_visit())
    }

    /// `row` has yet to compose what it holds now.
    fn row_waits(&self, row: u32) -> bool {
        self.charge_row_visit();
        (self.row_passes(row) > 0
            && (self.indirect_dirty_rows.contains(&row)
                || self.direct_promotion_dirty_rows.contains(&row)
                || self.direct_animated_dirty_rows.contains(&row)))
            || self.compose_planner.is_pending(row)
    }

    /// Every row of `installed`'s has composed what it held when the last frame
    /// planned. Asked in a drain, on its clock: it starts at the rows that
    /// frame took and stops at one still waiting, so a cluster's size alone
    /// never spends the drain.
    fn arrival_composed(&self, installed: &InstalledCluster) -> bool {
        let arrivals = &self.compose_pace.arrivals;
        arrivals
            .binary_search_by_key(&installed.serial, |arrival| arrival.serial)
            .is_ok_and(|at| {
                let Arrival { rows, composed, .. } = &arrivals[at];
                !rows[*composed..].iter().any(|&row| self.row_waits(row))
            })
    }

    /// A test may price a row looked at.
    fn charge_row_visit(&self) {
        #[cfg(test)]
        self.limits.clock.charge_row();
    }

    /// The next promotion takes `installed`: the compose it waits on has run.
    /// A capped frame can reach a cluster's epoch without its rows, so there
    /// each of them must have composed too.
    pub(super) fn may_promote(&self, installed: &InstalledCluster) -> bool {
        rows::installed_cluster_is_sampleable(
            installed,
            self.indirect_compose_epoch,
            self.direct_compose_epoch,
        ) && (self.compose_pace.phase == ComposePhase::Playing || self.arrival_composed(installed))
    }

    /// Some landed cluster `of` holds for will be sampleable by a later drain,
    /// or some cluster turned so in this one, which its controller has yet to
    /// hear. A cluster whose compose no frame brings is not one of them: a set
    /// no frame composes, or a compose the last frame refused.
    pub(super) fn a_cluster_will_turn_sampleable(&self, of: impl Fn(&u32) -> bool) -> bool {
        let composed = !self.compose_pace.unframed && !self.compose_pace.refused;
        self.stream.promotion_landed()
            || self.installed.iter().any(|(cluster_id, installed)| {
                installed.landed
                    && of(cluster_id)
                    && !self.sampleable.contains(cluster_id)
                    && (composed
                        || !self.pending_promotion.contains(cluster_id)
                        || self.may_promote(installed))
            })
    }

    /// The rows the last planned frame composes, by pass in encode order.
    #[cfg(test)]
    pub(in crate::render) fn planned_rows_for_test(&self) -> [Vec<u32>; 3] {
        let plan = self.compose_frame_plan.as_ref();
        plan.map_or_else(Default::default, |plan| {
            plan.ordered().map(|pass| pass.rows().to_vec())
        })
    }

    /// Fail `passes`, and no other, from here on.
    #[cfg(any(test, feature = "test-seams"))]
    pub(super) fn fail_compose_passes(&mut self, passes: &[ComposePass]) {
        self.compose_pace.failing = passes.to_vec();
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub(super) fn injected_compose_failure(
        &self,
        pass: ComposePass,
    ) -> Result<(), ShResidencyDrainError> {
        if self.compose_pace.failing.contains(&pass) {
            return Err(ShResidencyDrainError::GpuCapacity {
                reason: "injected compose failure",
            });
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "compose_pace_tests.rs"]
mod tests;
