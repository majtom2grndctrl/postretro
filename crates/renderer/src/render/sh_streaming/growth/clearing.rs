//! A shrink's clearing: each drain, live records past the pool's new size
//! move below it, a bounded slice, until none is left there. Nothing demanded
//! leaves: undemanded clusters go by the controller's own evictions, and
//! optional ones only once no room is left for a move.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)
//!
//! A move is a copy inside the live pool, so clearing creates no generation
//! and may stop after any drain, the pool as good as before. The mirrors
//! repoint as the move is asked for. The GPU's words repoint in its request's
//! last slice, after every copy. Compose may write the old range between the
//! two, so the moved rows compose again from the landing drain on.

use super::super::drain_limits::LimitedStep;
use super::super::gpu::{
    GrowthPlan, MoveRequest, ShStreamJob, WORD_SPAN_MAX_GAP, capture_moment_texels, move_copies,
    row_move_copies,
};
use super::super::landing::LandingNote;
use super::super::pool_admission::Departures;
use super::super::pool_demand::PoolCap;
use super::super::requests::{WordRequest, merge_word_runs};
use super::super::word_changes::EVICTION_WORD_SPAN_MAX_GAP;
use super::super::*;
use super::Phase;
use super::resize::ShPoolResizeEnd;
use crate::render::GpuDevice;

/// The most probe words one drain's moves repoint, a node covering more than
/// it alone. Provisional.
const MOVE_WORDS: usize = 8_192;

/// Where a shrink's clearing stands.
#[derive(Debug, Clone)]
pub(super) struct ClearCursor {
    /// What the shrink creates once the pool is clear.
    pub(super) plan: GrowthPlan,
    /// The last request a move must follow: one move is out at a time.
    pub(super) after: u64,
    next_node: u32,
    /// The next sparse family, by its place in the cap, and its next row.
    family: usize,
    next_row: u32,
    /// This pass met a record no free range below the cap holds.
    short: bool,
    /// The pools' release epoch as this pass began: once it has moved, a range
    /// came back that may hold what was short.
    epoch: u64,
    /// A whole pass was short: optional clusters must leave, unless a range
    /// has come back since it began.
    wants_victims: bool,
    /// The short pass ran beside an open placement or undo, whose ranges come
    /// back uncounted.
    beside_open: bool,
}

impl ClearCursor {
    pub(super) fn new(plan: GrowthPlan, requested: u64) -> Self {
        Self {
            plan,
            after: requested,
            next_node: 0,
            family: 0,
            next_row: 0,
            short: false,
            epoch: 0,
            wants_victims: false,
            beside_open: false,
        }
    }

    /// Walk the records again from the first.
    fn restart(&mut self) {
        self.next_node = 0;
        self.family = 0;
        self.next_row = 0;
        self.short = false;
        self.wants_victims = false;
        self.beside_open = false;
    }

    fn at_start(&self) -> bool {
        (self.next_node, self.family, self.next_row) == (0, 0, 0)
    }
}

/// What one drain's moves come to, against their bounds.
#[derive(Default)]
struct Moves {
    request: MoveRequest,
    walked: u32,
    slots: u32,
    row_bytes: u64,
    copies: u32,
    /// Runs of compose words to capture, and the probes whose texel names a
    /// moved slot, with its sampled word before the move.
    word_runs: Vec<(u32, u32)>,
    words: usize,
    priors: Vec<(u32, u32)>,
    /// The affinity rows under them, in any order.
    affinity_rows: Vec<u32>,
}

/// How a pass over the records went.
#[derive(PartialEq, Eq)]
enum Pass {
    /// A bound stopped it.
    Stopped,
    Finished,
}

impl super::ShGrowth {
    fn clear_cursor(&mut self) -> Option<&mut ClearCursor> {
        match &mut self.open.as_mut()?.phase {
            Phase::Clearing { cursor } => Some(cursor),
            _ => None,
        }
    }

    /// The open shrink found no room below its new size: the controller names
    /// the optional clusters that may leave.
    pub(in crate::render::sh_streaming) fn wants_victims(&self) -> bool {
        self.open.as_ref().is_some_and(
            |open| matches!(&open.phase, Phase::Clearing { cursor } if cursor.wants_victims),
        )
    }
}

impl ShResidencyState {
    /// For a shrink short of room, evict `victims` in the controller's order
    /// until one frees something, into the drain's last eviction request. Room
    /// that came back since the short pass is looked at first. With nothing
    /// left that could free any, the shrink ends.
    pub(in crate::render::sh_streaming) fn evict_for_shrink(
        &mut self,
        request: &mut WordRequest,
        references: &ProbeDepthTileReferences,
        victims: Vec<u32>,
        mandatory: &[u32],
        departures: &Departures,
        outcome: &mut ShDrainOutcome,
    ) -> Result<(), ShResidencyDrainError> {
        if !self.growth.wants_victims()
            || self.growth.resize.resizes_refused
            || self.open_eviction.is_some()
            || departures.any_left(self)
            || self.shrink_room_came_back()
        {
            return Ok(());
        }
        for victim in victims {
            let lands = self
                .installed
                .get(&victim)
                .is_some_and(|installed| installed.landed);
            if !lands {
                continue;
            }
            if !self.budget.may_continue(LimitedStep::Eviction) {
                return Ok(());
            }
            self.start_eviction(victim)?;
            let Some((cluster_id, _)) = self.continue_eviction(request, references)? else {
                return Ok(());
            };
            outcome.evicted.push(cluster_id);
            if self.shrink_room_came_back() {
                return Ok(());
            }
        }
        // Without a mandatory set the controller names no victim, and work
        // still on its way may yet become one, or free its room. A mandatory
        // cluster does neither.
        let unsettled = self.open_placement.is_some()
            || !self.open_undos.is_empty()
            || self.a_victim_is_on_its_way(mandatory);
        if mandatory.is_empty() || unsettled {
            return Ok(());
        }
        match self.growth.clear_cursor() {
            Some(cursor) if cursor.beside_open => cursor.restart(),
            _ => self.stop_planned_resize(Some(ShPoolResizeEnd::DoesNotFit)),
        }
        Ok(())
    }

    /// An installed cluster outside `mandatory`, sorted, that is not yet
    /// sampleable and will be.
    pub(in crate::render::sh_streaming) fn a_victim_is_on_its_way(
        &self,
        mandatory: &[u32],
    ) -> bool {
        let optional = |cluster_id: &u32| mandatory.binary_search(cluster_id).is_err();
        let mut installed = self.installed.iter();
        installed.any(|(id, installed)| !installed.landed && optional(id))
            || self.a_cluster_will_turn_sampleable(optional)
    }

    /// A range came back to a pool since the open shrink's last pass began.
    fn shrink_room_came_back(&mut self) -> bool {
        let epoch = self.release_epoch();
        self.growth
            .clear_cursor()
            .is_some_and(|cursor| cursor.epoch != epoch)
    }

    /// Moves whenever a range comes back to any pool.
    fn release_epoch(&self) -> u64 {
        let sparse = self.sparse_pools.values();
        sparse.fold(self.dense_slots.epoch(), |sum, pool| {
            sum + pool.entries.epoch() + pool.tiles.epoch()
        })
    }

    /// An open shrink's share of the drain, after everything else it sends.
    pub(in crate::render::sh_streaming) fn clear_for_shrink(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        sh: &crate::render::sh_volume::ShVolumeResources,
        departures: &Departures,
    ) -> Result<(), ShResidencyDrainError> {
        let refused = self.growth.resize.resizes_refused;
        let leaving = self.open_eviction.is_some() || departures.any_left(self);
        let Some(cursor) = self.growth.clear_cursor() else {
            return Ok(());
        };
        if refused || leaving {
            return Ok(());
        }
        let after = cursor.after;
        let mut cursor = cursor.clone();
        if !self.stream.settled_through(after) {
            return Ok(());
        }
        let Some(cap) = self.growth.cap().cloned() else {
            return Ok(());
        };
        if self.ends_within(&cap) {
            self.drop_move_scratch();
            if let Some(open) = self.growth.open.as_mut() {
                open.phase = Phase::Creating {
                    plan: cursor.plan,
                    requested: false,
                };
                open.drains = 0;
            }
            return Ok(());
        }
        if cursor.wants_victims {
            if cursor.epoch == self.release_epoch() {
                return Ok(());
            }
            cursor.restart();
        }
        if cursor.at_start() {
            cursor.epoch = self.release_epoch();
        }
        let mut moves = Moves::default();
        let pass = self.walk_moves(&mut cursor, &cap, &mut moves)?;
        if !moves.request.is_empty() {
            self.send_moves(device, queue, sh, moves)?;
            cursor.after = self.stream.requested();
        }
        if pass == Pass::Finished {
            // Records an open placement or undo names are left for the next
            // pass: it will have finished with them.
            let short = cursor.short;
            cursor.restart();
            cursor.wants_victims = short;
            cursor.beside_open = self.open_placement.is_some() || !self.open_undos.is_empty();
        }
        if let Some(open) = self.growth.clear_cursor() {
            *open = cursor;
        }
        Ok(())
    }

    /// Every live range, one an open placement or undo holds included, ends
    /// by `cap`.
    fn ends_within(&self, cap: &PoolCap) -> bool {
        self.dense_slots.capacity <= cap.dense_slots
            && self
                .sparse_pools
                .iter()
                .all(|(&section_id, pool)| pool.ends_within(cap.row_cap(section_id)))
    }

    /// Walk on from the cursor, moving each live record past the cap that a
    /// free range below it holds. The first goes whatever its size.
    fn walk_moves(
        &mut self,
        cursor: &mut ClearCursor,
        cap: &PoolCap,
        moves: &mut Moves,
    ) -> Result<Pass, ShResidencyDrainError> {
        let Some(pools) = self.gpu.as_ref() else {
            return Ok(Pass::Finished);
        };
        let shape = pools.shape;
        let atlases = pools.live_atlases().len() as u32;
        let bounds = self.slice_bounds();
        let (named_nodes, named_rows) = self.named_by_open_work();
        if self.dense_slots.capacity > cap.dense_slots {
            while cursor.next_node < self.node_slots.ordinals() {
                let ordinal = cursor.next_node;
                if moves.walked >= bounds.walk {
                    return Ok(Pass::Stopped);
                }
                moves.walked += 1;
                let past = self
                    .node_slots
                    .get(ordinal)
                    .filter(|range| range.end() > cap.dense_slots)
                    .filter(|_| named_nodes.binary_search(&ordinal).is_err());
                if let Some(from) = past {
                    if !moves.room(bounds, from.len, 0) || !self.may_move(moves) {
                        return Ok(Pass::Stopped);
                    }
                    match self.dense_slots.allocate_below(from.len, cap.dense_slots)? {
                        Some((to, _)) => {
                            moves.slots += from.len;
                            moves.copies += move_copies(shape, from, to) * atlases;
                            self.repoint_node(ordinal, from, to, moves)?;
                        }
                        None => cursor.short = true,
                    }
                }
                cursor.next_node += 1;
            }
        }
        let families: Vec<u32> = cap.sparse.keys().copied().collect();
        while let Some(&section_id) = families.get(cursor.family) {
            let row_cap = cap.row_cap(section_id);
            let left = bounds.walk.saturating_sub(moves.walked) as usize;
            let live: Vec<_> = self
                .sparse_pools
                .get(&section_id)
                .filter(|pool| !pool.ends_within(row_cap))
                .into_iter()
                .flat_map(|pool| pool.live_rows_from(cursor.next_row))
                .take(left + 1)
                .collect();
            for (row, entries, tiles) in live {
                if moves.walked >= bounds.walk {
                    return Ok(Pass::Stopped);
                }
                moves.walked += 1;
                if !cap.holds_row(section_id, (entries, tiles))
                    && named_rows.binary_search(&(section_id, row)).is_err()
                {
                    let bytes = u64::from(entries.len) * 8 + u64::from(tiles.len) * 2 + 8;
                    if !moves.room(bounds, 0, bytes) || !self.may_move(moves) {
                        return Ok(Pass::Stopped);
                    }
                    let pool = self
                        .sparse_pools
                        .get_mut(&section_id)
                        .ok_or(ShResidencyDrainError::SlotOverflow)?;
                    match pool.move_row_below(row, row_cap)? {
                        Some(moved) => {
                            moves.row_bytes += bytes;
                            moves.copies += row_move_copies(&moved);
                            moves.request.rows.push((section_id, moved));
                        }
                        None => cursor.short = true,
                    }
                }
                cursor.next_row = row + 1;
            }
            cursor.family += 1;
            cursor.next_row = 0;
        }
        Ok(Pass::Finished)
    }

    /// The drain's clock allows another move: its first always, unless the
    /// drain runs on what another left and nothing of that one waits on it.
    fn may_move(&mut self, moves: &Moves) -> bool {
        let first = moves.request.is_empty();
        (first && self.growth.resize.awaited) || self.budget.may_take(first)
    }

    /// The nodes and rows an open placement or undo names, each sorted: it
    /// holds the addresses it was planned at.
    pub(super) fn named_by_open_work(&self) -> (Vec<u32>, Vec<(u32, u32)>) {
        let journals = || {
            self.open_placement
                .iter()
                .map(|open| &open.journal)
                .chain(&self.open_undos)
        };
        let mut nodes: Vec<u32> = journals().flat_map(InstallJournal::named_nodes).collect();
        let mut rows: Vec<_> = journals().flat_map(InstallJournal::named_rows).collect();
        nodes.sort_unstable();
        rows.sort_unstable();
        (nodes, rows)
    }

    /// Node `ordinal` lives at `to` from here: its slots, and every word of
    /// its probes that named one, moved by the same distance.
    fn repoint_node(
        &mut self,
        ordinal: u32,
        from: PoolRange,
        to: PoolRange,
        moves: &mut Moves,
    ) -> Result<(), ShResidencyDrainError> {
        let node = self.node_index.node(ordinal);
        let grid = self.grid_dimensions;
        let side = 4u32 << node.scale;
        let axis = |at: usize| {
            let start = node.brick_origin[at] * 4;
            start..(start + side).min(grid[at])
        };
        let repointed = |word: u32| -> Result<u32, ShResidencyDrainError> {
            let slot = word >> PROBE_INDIRECTION_SLOT_SHIFT;
            if word == 0 {
                return Ok(0);
            }
            if slot < from.start || slot >= from.end() {
                return Err(ShResidencyDrainError::SlotOverflow);
            }
            rewrite_slot(word, to.start + (slot - from.start))
        };
        // One bit a brick along x, by the brick's y and z: a merged node covers
        // thousands of probes and a row lookup apiece would cost the frame.
        let bricks = 1usize << node.scale;
        let mut rows_seen = vec![0u32; bricks * bricks];
        for z in axis(2) {
            for y in axis(1) {
                let [by, bz] =
                    [(y, 1), (z, 2)].map(|(at, of)| (at / 4 - node.brick_origin[of]) as usize);
                let seen = &mut rows_seen[by + bz * bricks];
                let line = grid[0] * (y + grid[1] * z);
                for dense in axis(0).map(|x| line + x) {
                    if self.node_index.of_dense(dense) != ordinal {
                        continue;
                    }
                    let at = dense as usize;
                    let compose = self.compose_words[at];
                    if compose == 0 {
                        continue;
                    }
                    self.compose_words[at] = repointed(compose)?;
                    moves.words += 1;
                    match moves.word_runs.last_mut() {
                        Some((_, end)) if *end == dense => *end += 1,
                        _ => {
                            // Its compose words, and at most its texels.
                            moves.copies += 2;
                            moves.word_runs.push((dense, dense + 1));
                        }
                    }
                    let sampled = self.sampled_words[at];
                    if sampled != 0 {
                        self.sampled_words[at] = repointed(sampled)?;
                        moves.priors.push((dense, sampled));
                    }
                    let brick = 1 << ((dense - line) / 4 - node.brick_origin[0]);
                    if *seen & brick == 0 {
                        *seen |= brick;
                        moves
                            .affinity_rows
                            .push(self.affinity_row_for_dense(dense)?);
                    }
                }
            }
        }
        self.node_slots.insert(ordinal, to);
        moves.request.nodes.push((from, to));
        Ok(())
    }

    /// Send the drain's moves as one request, then return the ranges they
    /// left: a later request may write there, and it lands after this one.
    fn send_moves(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        sh: &crate::render::sh_volume::ShVolumeResources,
        moves: Moves,
    ) -> Result<(), ShResidencyDrainError> {
        let references = sh.depth_tiles.references();
        let Moves {
            mut request,
            mut word_runs,
            mut priors,
            mut affinity_rows,
            ..
        } = moves;
        // Beside an open placement or undo, across no gap: a word between two
        // runs may be its, whose tiles no request has written yet. Else as an
        // install's: every copy more is GPU time in one slice.
        let gap = match self.open_placement.is_some() || !self.open_undos.is_empty() {
            true => EVICTION_WORD_SPAN_MAX_GAP,
            false => WORD_SPAN_MAX_GAP,
        };
        merge_word_runs(&mut word_runs, gap);
        #[cfg(test)]
        self.growth.move_word_copies.push(word_runs.len());
        request
            .words
            .compose
            .capture(&self.compose_words, &word_runs)?;
        priors.sort_unstable_by_key(|&(dense, _)| dense);
        let updates = priors
            .iter()
            .map(|&(dense, _)| {
                let probe = self
                    .base_metadata
                    .probes
                    .get(dense as usize)
                    .ok_or(ShResidencyDrainError::SlotOverflow)?;
                Ok((dense, probe.mean_distance, probe.mean_sq_distance))
            })
            .collect::<Result<Vec<_>, ShResidencyDrainError>>()?;
        request.words.moments = capture_moment_texels(
            &self.sampled_words,
            &updates,
            self.grid_dimensions,
            references,
        )?;
        #[cfg(feature = "dev-tools")]
        if !priors.is_empty() {
            self.probe_readback.sample_words_changed();
        }
        for &(from, _) in &request.nodes {
            self.dense_slots.release(from)?;
            #[cfg(feature = "dev-tools")]
            self.probe_readback.retire_slots(from.start..from.end());
        }
        for (section_id, row) in &request.rows {
            let pool = self
                .sparse_pools
                .get_mut(section_id)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
            pool.release_moved(row)?;
        }
        let counters = &mut self.growth.counters;
        counters.nodes_moved += request.nodes.len() as u64;
        counters.rows_moved += request.rows.len() as u64;
        let serial = self.note_texel_request(references, priors);
        let grid = self.grid_dimensions;
        let pools = self
            .gpu
            .as_mut()
            .ok_or(ShResidencyDrainError::GpuCapacity {
                reason: "a shrink moves records with no GPU pools",
            })?;
        let targets = pools.move_targets(device, &request, &sh.mover_channel, grid);
        let job = ShStreamJob::Move {
            request,
            targets,
            record_cap: self.landing_bound(),
        };
        affinity_rows.sort_unstable();
        affinity_rows.dedup();
        let note = LandingNote::Move {
            serial,
            rows: affinity_rows,
        };
        self.send_stream_job(device, queue, Box::new(job), note)
    }

    /// A move landed: the words name the new slots, whose composed tiles are
    /// as old as the copy. Every row under them composes again.
    pub(in crate::render::sh_streaming) fn land_move(&mut self, rows: Vec<u32>) {
        for row in rows {
            self.indirect_dirty_rows.insert(row);
            if self.direct_required && self.direct_compose_required {
                self.direct_promotion_dirty_rows.insert(row);
                self.direct_animated_dirty_rows.insert(row);
            }
        }
    }
}

impl Moves {
    /// The slice has room for a record of `slots` or `bytes`: an empty one
    /// takes any.
    fn room(&self, bounds: super::SliceBounds, slots: u32, bytes: u64) -> bool {
        self.request.is_empty()
            || (self.slots + slots <= bounds.slots
                && self.row_bytes + bytes <= bounds.row_bytes
                && self.copies < bounds.copies
                && self.words < MOVE_WORDS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drain_takes_one_move_of_any_size_then_only_what_fits_every_bound() {
        let bounds = super::super::SliceBounds {
            slots: 100,
            row_bytes: 1_000,
            walk: 1,
            copies: 10,
        };
        assert!(Moves::default().room(bounds, 101, 1_001));

        let held = |slots, row_bytes, copies, words| {
            let node = PoolRange { start: 0, len: 1 };
            let mut moves = Moves {
                slots,
                row_bytes,
                copies,
                words,
                ..Moves::default()
            };
            moves.request.nodes.push((node, node));
            moves
        };
        let within = held(60, 600, 9, MOVE_WORDS - 1);
        assert!(within.room(bounds, 40, 400));
        assert!(!within.room(bounds, 41, 0));
        assert!(!within.room(bounds, 0, 401));
        assert!(!held(0, 0, 10, 0).room(bounds, 1, 1));
        assert!(!held(0, 0, 0, MOVE_WORDS).room(bounds, 1, 1));
    }
}
