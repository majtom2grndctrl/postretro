//! Lightmap's half of the level-scope drain: ready offers, batches, outcomes.
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use postretro_level_loader::{
    DrainBounds, LightmapBlockClass, LightmapDrainBatch, LightmapDrainOutcome, LightmapRefusal,
    LightmapTarget,
};

use super::*;
use crate::streaming::drain_budget::DrainItem;
use crate::streaming::shared_drain::{LoadOffers, LoadShare};

impl LightmapResidencyController {
    /// Target units a drain's slice carries: one play drain's count, or every
    /// unit when the drain's bounds are lifted.
    fn slice_count(&self, lifted: bool) -> usize {
        match lifted {
            true => usize::MAX,
            false => self.play_slice_size(),
        }
    }

    /// Chooses this drain's target slice, then offers every ready pair the
    /// batch may carry to the shared drain as one item, so a pair is admitted
    /// or deferred whole. Nothing is offered while the renderer has not yet
    /// returned the previous batch's outcome, nor while the level's pools
    /// hold still, nor while [`MAX_PLACED_BATCHES_OUT`] batches of placed
    /// pairs are out. A pair whose block's target change waits on a later
    /// slice is not offered either: it stays with the controller, its permit
    /// and bytes held, until the drain whose slice carries it. A waiter is
    /// never offered, as it rides the first batch after the hold uncharged,
    /// nor is a pair the renderer's frame budget cut (`cut_pairs.rs`).
    /// An offered or held-back pair is marked for this frame's miss cause.
    ///
    /// A `lifted` drain's slice carries every unit. Nothing retargets
    /// between this offer and the batch [`Self::finish_drain`] builds, so the
    /// batch sends exactly this slice.
    pub(crate) fn offer_ready(
        &mut self,
        drain: &mut LoadOffers<'_>,
        lifted: bool,
    ) -> Result<(), LightmapResidencyError> {
        self.offered_slice = None;
        if self.drain_outstanding {
            return Ok(());
        }
        let slice = (!self.held).then(|| self.choose_slice(self.slice_count(lifted)));
        self.offered_slice = slice;
        let epoch = self.miss_epoch;
        for &block in self.ready.keys() {
            let Some(target) = self.slots[block as usize].target else {
                continue;
            };
            let mark = if self.held {
                Some(FrameMarks::HELD)
            } else if self.waits_on_slice(block, slice.as_ref()) {
                Some(FrameMarks::SLICE_WAIT)
            } else if self.slots[block as usize].waiting
                || self.slots[block as usize].cut_since.is_some()
            {
                None
            } else if self.placed_out.len() >= MAX_PLACED_BATCHES_OUT {
                Some(FrameMarks::STREAM_FULL)
            } else {
                let facts = self.map.facts(block);
                drain.offer(
                    DrainItem::pair(
                        target.rank(block),
                        facts.lightmap_bytes,
                        facts.shadowmask_bytes,
                    )
                    .map_err(|_| LightmapResidencyError::DrainBytesOverflow)?,
                );
                Some(FrameMarks::OFFERED)
            };
            if let Some(mark) = mark {
                self.slots[block as usize].marks.mark(epoch, mark);
            }
        }
        Ok(())
    }

    /// Builds this drain's batch after the shared admission: the slice
    /// [`Self::offer_ready`] chose, as a target reset on the generation's
    /// first drain or as deltas against what was sent, and the admitted
    /// pairs. `None` while the previous batch's outcome is outstanding; its
    /// deltas wait.
    ///
    /// A `lifted` drain, behind a loading screen, sends every unit, a reset's
    /// included. No world frame is presented, and the renderer reserves room
    /// for a whole reset in one tallest-first pass; a level entry sent in
    /// slices packs worse and repacks early. Any other drain sends one slice.
    pub(crate) fn finish_drain(
        &mut self,
        drain: LoadShare<'_>,
        lifted: bool,
    ) -> Result<Option<LightmapDrainBatch>, LightmapResidencyError> {
        if self.drain_outstanding {
            return Ok(None);
        }
        let mut batch = self.build_batch_sliced(
            drain.admitted_keys(StreamResource::LightmapBlock),
            self.slice_count(lifted),
        )?;
        batch.bounds = if lifted {
            DrainBounds::Lifted
        } else {
            DrainBounds::Play
        };
        Ok(Some(batch))
    }

    /// The batch carrying `admitted` ready pairs, the cut pairs and every
    /// waiter its slice allows (cut pairs also as the batches out allow:
    /// `cut_pairs.rs`), plus the next slice of target units. While the
    /// level's pools hold still the batch is empty: the hold's next slice.
    /// Its deltas net in `pending_delta`, and the batches after the hold
    /// carry them a slice at a time. Marks the batch outstanding until
    /// [`Self::apply_outcome`].
    #[cfg(test)]
    pub(super) fn build_batch(
        &mut self,
        admitted: impl IntoIterator<Item = u32>,
    ) -> Result<LightmapDrainBatch, LightmapResidencyError> {
        self.build_batch_sliced(admitted, self.play_slice_size())
    }

    /// [`Self::build_batch`] with slices of up to `count` target units. It
    /// sends the slice this drain's offer chose at that count; a build with
    /// no offer before it chooses its own.
    pub(super) fn build_batch_sliced(
        &mut self,
        admitted: impl IntoIterator<Item = u32>,
        count: usize,
    ) -> Result<LightmapDrainBatch, LightmapResidencyError> {
        let mut batch = LightmapDrainBatch {
            generation: self.generation,
            content_tag: self.content_tag,
            ..LightmapDrainBatch::default()
        };
        self.in_flight_sent.clear();
        self.in_flight_reset = false;
        self.in_flight_slice = count;
        let offered = self.offered_slice.take();
        if self.held {
            // A held failure owes no reset (`abort_drain`), and the hold
            // begins only after a batch the renderer accepted.
            debug_assert!(!self.reset.owed(), "a held level owes a reset");
            if admitted.into_iter().next().is_some() {
                return Err(LightmapResidencyError::InvalidDrainOutcome(
                    "a pair was admitted while the level's pools hold still".into(),
                ));
            }
            self.drain_outstanding = true;
            self.counters.drains += 1;
            return Ok(batch);
        }
        let slice = match offered {
            Some(slice) if slice.count() == count => slice,
            _ => self.choose_slice(count),
        };
        self.send_slice(slice, &mut batch);
        for block in admitted {
            if self.slots[block as usize].waiting {
                return Err(LightmapResidencyError::InvalidDrainOutcome(format!(
                    "waiter {block} was admitted: a waiter is never offered"
                )));
            }
            if self.slots[block as usize].cut_since.is_some() {
                return Err(LightmapResidencyError::InvalidDrainOutcome(format!(
                    "cut pair {block} was admitted: a cut pair is never offered"
                )));
            }
            if self.waits_on_slice(block, None) {
                return Err(LightmapResidencyError::InvalidDrainOutcome(format!(
                    "block {block} was admitted ahead of its target change"
                )));
            }
            let Some(prepared) = self.ready.remove(&block) else {
                return Err(LightmapResidencyError::InvalidDrainOutcome(format!(
                    "admitted block {block} is not ready"
                )));
            };
            self.slots[block as usize].phase = BlockPhase::InDrain;
            self.in_drain.push(block);
            batch.ready.push(prepared);
        }
        // Cut pairs, uncharged: the renderer places them ahead of the new.
        self.carry_cut_pairs(&mut batch);
        // Every waiter whose target change this batch or an earlier one sent
        // rides along uncharged: the shared drain never saw it. The rest wait
        // for the batch that carries theirs. A waiter is always ready and
        // targeted, as an untargeted ready pair is released; the ready map is
        // in block order, so the list sorts.
        for &block in self.ready.keys() {
            if self.slots[block as usize].waiting && !self.waits_on_slice(block, None) {
                batch.waiters.push(block);
            }
        }
        self.in_drain_waiters.clear();
        self.in_drain_waiters.extend_from_slice(&batch.waiters);
        for &block in &batch.waiters {
            let prepared = self.ready.remove(&block).expect("a waiter is ready");
            let slot = &mut self.slots[block as usize];
            slot.waiting = false;
            slot.phase = BlockPhase::InDrain;
            self.in_drain.push(block);
            batch.ready.push(prepared);
        }
        self.drain_outstanding = true;
        self.counters.drains += 1;
        Ok(batch)
    }

    /// Takes back ownership after the renderer consumed the outstanding
    /// batch. Every drained pair is installed, placed, refused (band only),
    /// deferred, band-cut, or failed exactly once; a placed one installs in a
    /// later outcome, when its batch lands. Only resident, non-mandatory
    /// blocks may be evicted. The whole outcome is validated before any state
    /// changes.
    pub(crate) fn apply_outcome(
        &mut self,
        outcome: LightmapDrainOutcome,
    ) -> Result<(), LightmapResidencyError> {
        self.validate_outcome(&outcome)?;
        self.validate_cuts(&outcome)?;
        // Applied equals sent; the time it took sizes later slices.
        self.slice_cost.observe(
            outcome.target_units_applied,
            outcome.target_apply_ns,
            self.in_flight_slice,
        );
        self.warn_growth(&outcome.pool);
        self.apply_cuts(&outcome);
        for kind in PoolKind::ALL {
            for &item in &outcome.room_reserved[kind] {
                self.set_room_reserved(kind, item, true);
            }
            for &item in &outcome.room_returned[kind] {
                self.set_room_reserved(kind, item, false);
            }
        }
        for &block in &outcome.placed {
            self.place(block);
        }
        if !outcome.placed.is_empty() {
            self.placed_out.push_back(outcome.placed.len());
        }
        for &block in &outcome.installed {
            self.land_placed(block);
            self.residency.add_resident(self.map.facts(block));
            self.release_in_hand(block);
            self.slots[block as usize].phase = BlockPhase::Installed;
            self.counters.installs += 1;
        }
        // After the installs: a block that left the targets while its batch
        // was out is installed, then freed, in one outcome.
        for &block in &outcome.evicted {
            self.residency.remove_resident(self.map.facts(block));
            self.slots[block as usize].phase = BlockPhase::Absent;
            self.demand.recheck_if_held(block);
            self.counters.evictions += 1;
            self.requests_due = true;
        }
        let headroom = outcome.pool.map(|pool| pool.band_headroom_texels);
        for refusal in &outcome.refused {
            let block = refusal.block;
            self.release_in_hand(block);
            // Demand's own target decides, not the slot's: the slot's can be
            // the in-hand pair's hold, which a band block a non-portal frame
            // draws reads as visible, and that hold ended with the release.
            let demanded = self
                .demand
                .target(&self.map, block)
                .filter(|_| self.slots[block as usize].target.is_some());
            let Some(demanded) = demanded else {
                // It left demand while the batch was out. Released, as a
                // deferred pair whose target is gone is: filed, it would sit
                // Refused and indexed with nothing demanding it.
                self.slots[block as usize].phase = BlockPhase::Absent;
                self.demand.recheck_if_held(block);
                self.counters.departed_reads += 1;
                continue;
            };
            if demanded.class != LightmapBlockClass::Band {
                // Promoted out of the band while the batch was out, so the
                // band target the renderer turned away no longer stands.
                // Filed, it would sit Refused until a headroom lift. It
                // counts as a deferral and is read again, the renderer having
                // dropped its payload: the next batch carries its new target.
                self.slots[block as usize].phase = BlockPhase::Absent;
                self.demand.recheck_if_held(block);
                self.mark_frame(block, FrameMarks::DEFERRED);
                self.counters.deferrals += 1;
                continue;
            }
            let slot = &mut self.slots[block as usize];
            slot.phase = BlockPhase::Refused;
            slot.refused_headroom = headroom;
            slot.refused_by = refusal.short;
            self.file_refusal(block);
            self.demand.recheck_if_held(block);
            self.refused_blocks += 1;
            self.counters.refusals += 1;
        }
        for &block in &outcome.failed {
            // The payload could not fill its block: handled as a failed read.
            self.release_in_hand(block);
            self.counters.failed_installs += 1;
            let targeted = self.slots[block as usize].target.is_some();
            self.fail(
                block,
                targeted,
                "install",
                &"the renderer rejected its payload",
            );
        }
        for prepared in outcome.deferred {
            // A deferral is transient while a pool it must grow retires, and
            // lasts at the device limit. Either way the pair stays owned, and
            // in hand, for a later drain. One a held outcome hands back waits
            // the hold out, never offered again: the first batch after the
            // hold carries it uncharged.
            let block = prepared.block;
            if self.slots[block as usize].target.is_none() {
                // Its block left demand while the batch was out. It is
                // released, as a ready pair that leaves demand is: kept, it
                // would ride the next batch as an untargeted waiter, or sit
                // in hand unoffered.
                self.release_in_hand(block);
                self.slots[block as usize].phase = BlockPhase::Absent;
                self.counters.departed_reads += 1;
                continue;
            }
            self.slots[block as usize].phase = BlockPhase::Ready;
            if outcome.held {
                self.slots[block as usize].waiting = true;
                self.mark_frame(block, FrameMarks::HELD);
                self.counters.hold_deferrals += 1;
            } else if self.slots[block as usize].cut_since.is_some() {
                // Cut by the frame budget, not the pool: never offered or
                // charged again, it rides a later batch.
            } else {
                self.mark_frame(block, FrameMarks::DEFERRED);
                self.counters.deferrals += 1;
            }
            self.ready.insert(block, prepared);
        }
        self.note_hold(outcome.held, outcome.held_for_resize);
        self.note_growth_wait(outcome.growth_waits);
        let before = self.pool.map(|pool| pool.band_headroom_texels);
        let headroom_grew = PoolKind::ALL
            .iter()
            .any(|&kind| headroom[kind] > before[kind]);
        self.pool = outcome.pool;
        if headroom_grew {
            self.requests_due = true;
            self.unrefuse_with_room(before, headroom);
        }
        self.in_drain.clear();
        self.in_drain_waiters.clear();
        self.in_flight_sent.clear();
        self.drain_outstanding = false;
        debug_assert!(
            self.cut_queue
                .iter()
                .all(|&block| !self.slots[block as usize].waiting),
            "a cut pair is never a waiter"
        );
        Ok(())
    }

    /// Tracks the level hold across outcomes: one outcome a frame, from the
    /// request drain that begins a hold to the drain that ends it. A hold
    /// that ends past [`HOLD_CEILING_FRAMES`] is logged and counted, unless
    /// the level streams beside the running one. A planned resize's
    /// (`for_resize`) is counted apart and not logged.
    fn note_hold(&mut self, held: bool, for_resize: bool) {
        if held {
            self.held_for_resize = for_resize;
            if !self.held {
                self.counters.holds += 1;
                self.hold_frames = 0;
            }
            self.hold_frames += 1;
            self.counters.held_drains += 1;
        } else if self.held {
            // This drain ended the hold: a repack's last copy slice, or a
            // growth's or resize's swap.
            self.hold_frames += 1;
            let frames = std::mem::take(&mut self.hold_frames);
            self.held = false;
            if self.beside {
                return;
            }
            let counters = &mut self.counters;
            counters.longest_hold_frames = counters.longest_hold_frames.max(frames);
            if frames > HOLD_CEILING_FRAMES && self.held_for_resize {
                counters.resize_holds_past_ceiling += 1;
            } else if frames > HOLD_CEILING_FRAMES {
                counters.holds_past_ceiling += 1;
                log::warn!(
                    "[Lightmap streaming] A level hold lasted {frames} frames, past its \
                     {HOLD_CEILING_FRAMES}-frame ceiling: a repack plan, its copy slices or a \
                     pool growth took more drains than the ceiling allows"
                );
            }
        }
        self.held = held;
    }

    /// Tracks an unheld growth wait across outcomes: from the one that first
    /// says a sized growth `waits` to the first that does not, because it began
    /// or because demand no longer needs it. One that passes
    /// [`HOLD_CEILING_FRAMES`] is logged and counted once, as it passes: a
    /// growth never permitted is still reported. A level beside the running
    /// one reaches no ceiling.
    fn note_growth_wait(&mut self, waits: bool) {
        if !waits {
            self.growth_wait_frames = None;
            return;
        }
        let counters = &mut self.counters;
        counters.growth_waits += u64::from(self.growth_wait_frames.is_none());
        let frames = self.growth_wait_frames.map_or(1, |frames| frames + 1);
        self.growth_wait_frames = Some(frames);
        if self.beside {
            return;
        }
        counters.longest_growth_wait_frames = counters.longest_growth_wait_frames.max(frames);
        if frames == HOLD_CEILING_FRAMES + 1 {
            counters.growth_waits_past_ceiling += 1;
            log::warn!(
                "[Lightmap streaming] A pool growth passed its {HOLD_CEILING_FRAMES}-frame \
                 ceiling: it is sized and has not been let begin for {frames} frames, and the \
                 blocks it would seat stay missing"
            );
        }
    }

    /// The latest outcome held the level's pools still.
    #[cfg(test)]
    pub(crate) fn level_held(&self) -> bool {
        self.held
    }

    pub(crate) fn expect_growth_within(&mut self, layers: PerPool<u32>) {
        self.expected_layers = layers;
    }

    /// A growth is demand the pool's first generation did not hold. The renderer's
    /// pool knows no cell, so the warning is logged here, once per growth.
    fn warn_growth(&self, pools: &LightmapPoolReport) {
        for kind in PoolKind::ALL {
            if pools[kind].grew && pools[kind].layers > self.expected_layers[kind] {
                log::warn!(
                    "[Lightmap streaming] The {} pool grew to {} layers at camera cell {}: demand \
                     past the pool's first generation. It keeps that size for the level",
                    kind.name(),
                    pools[kind].layers,
                    self.camera_cell
                        .map_or_else(|| "none".to_owned(), |cell| cell.to_string()),
                );
            }
        }
    }

    /// The renderer failed the outstanding batch and rolled it back whole:
    /// no pair installed, no target changed, nothing evicted. Every drained
    /// pair returns to Absent, its buffers and permit released, to be read
    /// again; a held one is re-evaluated at the next demand update, so it is
    /// not read at the raised class its pair earned. Each counts as failed
    /// for this frame's misses. The renderer's targets are back where they
    /// stood before the batch, so each target change the batch carried
    /// returns to what was sent before it and waits, queued, for the next
    /// batch: work in the batch's own deltas, never a walk of every target.
    /// A failed reset batch is sent again as a reset. A held batch carries
    /// no target and no pair, and the renderer's rollback leaves the hold at
    /// the slice it failed, so the next batch is its next try. Does nothing
    /// without an outstanding batch.
    pub(crate) fn abort_drain(&mut self) {
        if !self.drain_outstanding {
            return;
        }
        self.offered_slice = None;
        if self.held {
            debug_assert!(self.in_drain.is_empty(), "a held batch carried a pair");
            self.drain_outstanding = false;
            self.counters.aborted_drains += 1;
            return;
        }
        for index in 0..self.in_drain.len() {
            let block = self.in_drain[index];
            self.release_in_hand(block);
            self.slots[block as usize].phase = BlockPhase::Absent;
            self.mark_frame(block, FrameMarks::FAILED);
            self.demand.recheck_if_held(block);
        }
        self.in_drain.clear();
        self.in_drain_waiters.clear();
        self.drain_outstanding = false;
        let reset = std::mem::take(&mut self.in_flight_reset);
        if reset {
            // Owed again: what its slice sent goes back to unsent, and the
            // deltas queued against it while it was out net away.
            let slots = &mut self.slots;
            self.reset
                .owe_again(|block| slots[block as usize].sent = None);
            self.drop_pending_deltas();
        }
        // A reset batch's record is its slice. It also restores a sliced
        // block untargeted while the batch was out, which the reset's list no
        // longer holds; the reset owed again resends the rest, so nothing
        // queues as a delta. A delta batch's changes queue again, or net
        // against a target changed back while the batch was out.
        let mut sent = std::mem::take(&mut self.in_flight_sent);
        for &(block, before) in &sent {
            self.slots[block as usize].sent = before;
            let target = self.slots[block as usize].target;
            self.requeue_delta(block, target);
        }
        sent.clear();
        self.in_flight_sent = sent;
        self.counters.aborted_drains += 1;
    }

    fn validate_outcome(
        &mut self,
        outcome: &LightmapDrainOutcome,
    ) -> Result<(), LightmapResidencyError> {
        let invalid = |message: String| Err(LightmapResidencyError::InvalidDrainOutcome(message));
        if !self.drain_outstanding {
            return invalid("an outcome arrived with no batch outstanding".into());
        }
        // Each target unit the batch sent is one record here, its reset
        // slice's included.
        if let Err(error) = outcome.validate_applied(self.in_flight_sent.len()) {
            return invalid(error.to_string());
        }
        // A held drain carried no target, but it may land the repack plan the
        // hold waited on, whose band drop evicts: only band or untargeted
        // blocks, which the checks below hold every eviction to.
        let scratch = &mut self.outcome_scratch;
        scratch.clear();
        for &block in &outcome.installed {
            match self.slots.get(block as usize).map(|slot| slot.phase) {
                // Placed by an earlier drain: this one carried no pair of it.
                Some(BlockPhase::Placed) => {}
                Some(_) => scratch.push(block),
                None => return invalid(format!("installed block {block} is out of range")),
            }
        }
        scratch.extend(outcome.placed.iter().chain(&outcome.failed));
        scratch.extend(outcome.refused.iter().map(|refusal| refusal.block));
        scratch.extend(outcome.deferred.iter().map(|prepared| prepared.block));
        scratch.extend(&outcome.band_cut);
        scratch.sort_unstable();
        self.in_drain.sort_unstable();
        if *scratch != self.in_drain {
            return invalid(
                "installed, placed, refused, deferred, band-cut, and failed must account for every \
                 drained pair once"
                    .into(),
            );
        }
        for &LightmapRefusal { block, .. } in &outcome.refused {
            if !matches!(
                self.slots[block as usize].sent,
                Some(LightmapTarget {
                    class: LightmapBlockClass::Band,
                    ..
                })
            ) {
                return invalid(format!(
                    "block {block} was refused but is not a band target"
                ));
            }
        }
        for prepared in &outcome.deferred {
            if prepared.generation != self.generation || prepared.content_tag != self.content_tag {
                return invalid(format!(
                    "deferred block {} does not match this generation",
                    prepared.block
                ));
            }
        }
        let blocks = self.slots.len() as u32;
        for kind in PoolKind::ALL {
            let room = outcome.room_reserved[kind]
                .iter()
                .chain(&outcome.room_returned[kind]);
            if let Some(item) = room.copied().find(|&item| kind.block_of(item) >= blocks) {
                return invalid(format!(
                    "reserved-room item {item} of the {} pool is out of range",
                    kind.name()
                ));
            }
        }
        for &item in &outcome.room_reserved.mask {
            let block = PoolKind::Mask.block_of(item);
            let plane = mask_item_plane(item);
            if !self.map.facts(block).planes[plane] {
                return invalid(format!(
                    "reserved-room item {item} names mask plane {plane} of block {block}, \
                     which the block does not store"
                ));
            }
        }
        scratch.clear();
        scratch.extend(&outcome.installed);
        scratch.sort_unstable();
        if scratch.windows(2).any(|pair| pair[0] == pair[1]) {
            return invalid("an installed block repeats".into());
        }
        scratch.clear();
        scratch.extend(&outcome.evicted);
        scratch.sort_unstable();
        if scratch.windows(2).any(|pair| pair[0] == pair[1]) {
            return invalid("an evicted block repeats".into());
        }
        for &block in &outcome.evicted {
            let Some(slot) = self.slots.get(block as usize) else {
                return invalid(format!("evicted block {block} is out of range"));
            };
            // Evicted while its batch was out, reported where that landed: its
            // target may have come back since.
            if slot.phase == BlockPhase::Placed && outcome.installed.contains(&block) {
                continue;
            }
            if slot.phase != BlockPhase::Installed {
                return invalid(format!("evicted block {block} was not installed"));
            }
            if slot
                .sent
                .is_some_and(|target| target.class != LightmapBlockClass::Band)
            {
                return invalid(format!(
                    "block {block} is a mandatory or visible target and cannot be evicted"
                ));
            }
        }
        Ok(())
    }
}

impl LightmapResidencyController {
    /// The outcome's cut lists: each cut pair is deferred, owned back, once,
    /// and was sent mandatory or visible; each band cut was sent band; and
    /// no waiter is cut.
    fn validate_cuts(
        &mut self,
        outcome: &LightmapDrainOutcome,
    ) -> Result<(), LightmapResidencyError> {
        let invalid = |message: String| Err(LightmapResidencyError::InvalidDrainOutcome(message));
        let scratch = &mut self.outcome_scratch;
        scratch.clear();
        scratch.extend(&outcome.cut);
        scratch.sort_unstable();
        if scratch.windows(2).any(|pair| pair[0] == pair[1]) {
            return invalid("a cut pair repeats".into());
        }
        for &block in &outcome.cut {
            if !outcome
                .deferred
                .iter()
                .any(|prepared| prepared.block == block)
            {
                return invalid(format!("cut pair {block} did not come back deferred"));
            }
            let mandatory_or_visible = matches!(
                self.slots[block as usize].sent,
                Some(LightmapTarget { class, .. }) if class != LightmapBlockClass::Band
            );
            if !mandatory_or_visible {
                return invalid(format!(
                    "cut pair {block} was not sent mandatory or visible"
                ));
            }
        }
        for &block in &outcome.band_cut {
            let band = matches!(
                self.slots[block as usize].sent,
                Some(LightmapTarget {
                    class: LightmapBlockClass::Band,
                    ..
                })
            );
            if !band {
                return invalid(format!("band cut {block} is not a band target"));
            }
        }
        let waiters = &self.in_drain_waiters;
        if let Some(block) = outcome
            .cut
            .iter()
            .chain(&outcome.band_cut)
            .find(|block| waiters.binary_search(block).is_ok())
        {
            return invalid(format!("waiter {block} was cut: a waiter is never cut"));
        }
        Ok(())
    }
}
