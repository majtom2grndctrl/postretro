//! Lightmap's half of the level-scope drain: ready offers, batches, outcomes.
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use postretro_level_loader::{
    LightmapBlockClass, LightmapDrainBatch, LightmapDrainOutcome, LightmapRefusal, LightmapTarget,
};

use super::*;
use crate::streaming::drain_budget::DrainItem;
use crate::streaming::shared_drain::SharedDrain;

// Target slots a batch's build walked, for the proof that a rolled-back
// batch costs its own deltas and not a walk of every target.
#[cfg(test)]
thread_local!(static TARGET_WALK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });

#[cfg(test)]
pub(super) fn target_walk() -> u64 {
    TARGET_WALK.with(std::cell::Cell::get)
}

impl LightmapResidencyController {
    /// Offers every ready pair to the shared drain as one item, so a pair is
    /// admitted or deferred whole. Nothing is offered while the renderer has
    /// not yet returned the previous batch's outcome, nor while the level's
    /// pools hold still, nor while [`MAX_PLACED_BATCHES_OUT`] batches of
    /// placed pairs are out; a waiter is never offered, as it rides the first
    /// batch after the hold uncharged. An offered or held-back pair is marked
    /// for this frame's miss cause.
    pub(crate) fn offer_ready(
        &mut self,
        drain: &mut SharedDrain,
    ) -> Result<(), LightmapResidencyError> {
        if self.drain_outstanding {
            return Ok(());
        }
        let epoch = self.miss_epoch;
        for &block in self.ready.keys() {
            let slot = &mut self.slots[block as usize];
            let Some(target) = slot.target else {
                continue;
            };
            if self.held {
                slot.marks.mark(epoch, FrameMarks::HELD);
                continue;
            }
            // Its target waits for a reset slice, and the renderer turns
            // away an untargeted pair.
            if slot.waiting || self.reset.is_unsent(block) {
                continue;
            }
            if self.placed_out.len() >= MAX_PLACED_BATCHES_OUT {
                slot.marks.mark(epoch, FrameMarks::STREAM_FULL);
                continue;
            }
            slot.marks.mark(epoch, FrameMarks::OFFERED);
            let facts = self.map.facts(block);
            drain.offer(
                DrainItem::pair(
                    target.rank(block),
                    facts.lightmap_bytes,
                    facts.shadowmask_bytes,
                )
                .map_err(|_| LightmapResidencyError::DrainBytesOverflow)?,
            );
        }
        Ok(())
    }

    /// Builds this drain's batch after the shared admission: a target reset
    /// on the generation's first drain or the sorted deltas since the last
    /// batch, and the admitted pairs. `None` while the
    /// previous batch's outcome is outstanding; its deltas wait.
    ///
    /// A settling drain sends what is left of a reset whole. Settling
    /// presents no world frame, and the renderer reserves room for a whole reset
    /// in one tallest-first pass; a level entry sent in slices packs worse
    /// and repacks early. A play drain sends the next slice.
    pub(crate) fn finish_drain(
        &mut self,
        drain: &SharedDrain,
        settling: bool,
    ) -> Result<Option<LightmapDrainBatch>, LightmapResidencyError> {
        if self.drain_outstanding {
            return Ok(None);
        }
        let slice = match settling {
            true => usize::MAX,
            false => RESET_TARGETS_PER_DRAIN,
        };
        let mut batch =
            self.build_batch_sliced(drain.admitted_keys(StreamResource::LightmapBlock), slice)?;
        batch.settling = settling;
        Ok(Some(batch))
    }

    /// The batch carrying `admitted` ready pairs and every waiter, plus the
    /// target reset or deltas and the next reset slice. While the level's
    /// pools hold still the batch is empty: the hold's next slice. Its
    /// deltas net in `pending_delta`, and the first batch after the hold
    /// carries them whole. Marks the batch outstanding until
    /// [`Self::apply_outcome`].
    pub(super) fn build_batch(
        &mut self,
        admitted: impl IntoIterator<Item = u32>,
    ) -> Result<LightmapDrainBatch, LightmapResidencyError> {
        self.build_batch_sliced(admitted, RESET_TARGETS_PER_DRAIN)
    }

    /// [`Self::build_batch`] with reset slices of up to `slice` targets.
    pub(super) fn build_batch_sliced(
        &mut self,
        admitted: impl IntoIterator<Item = u32>,
        slice: usize,
    ) -> Result<LightmapDrainBatch, LightmapResidencyError> {
        let mut batch = LightmapDrainBatch {
            generation: self.generation,
            content_tag: self.content_tag,
            ..LightmapDrainBatch::default()
        };
        self.in_flight_sent.clear();
        self.in_flight_reset = false;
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
        // A reset batch owes no delta: its renderer knows no target, and
        // every target waits for a slice.
        let reset = self.reset.owed();
        #[cfg(test)]
        TARGET_WALK.with(|walk| walk.set(walk.get() + self.pending_delta.len() as u64));
        self.pending_delta.sort_unstable();
        for &block in &self.pending_delta {
            let unsent = self.reset.is_unsent(block);
            let slot = &mut self.slots[block as usize];
            slot.pending_delta = false;
            let now = slot.target.map(|target| target.wire(block));
            if reset || unsent || now == slot.sent {
                continue;
            }
            match now {
                Some(target) => batch.target_set.push(target),
                None => batch.target_remove.push(block),
            }
            self.in_flight_sent.push((block, slot.sent));
            slot.sent = now;
        }
        self.pending_delta.clear();
        self.counters.target_deltas += (batch.target_set.len() + batch.target_remove.len()) as u64;
        // The next reset slice: the reset itself, or deltas against it.
        let sliced = self.reset.next_slice(slice);
        #[cfg(test)]
        TARGET_WALK.with(|walk| walk.set(walk.get() + sliced.len() as u64));
        let mut targets = Vec::with_capacity(sliced.len());
        for &block in sliced {
            let slot = &mut self.slots[block as usize];
            debug_assert!(slot.sent.is_none(), "an unsent block was sent");
            slot.sent = slot.target.map(|target| target.wire(block));
            targets.extend(slot.sent);
            // A reset batch records its slice too: a block untargeted while
            // the batch is out leaves the reset's list, and only this record
            // restores it should the batch fail.
            self.in_flight_sent.push((block, None));
        }
        if reset {
            targets.sort_unstable_by_key(|target| target.block);
            batch.target_reset = Some(targets);
            self.in_flight_reset = true;
        } else if !targets.is_empty() {
            batch.target_set.extend(targets);
            batch.target_set.sort_unstable_by_key(|target| target.block);
        }
        for block in admitted {
            if self.slots[block as usize].waiting {
                return Err(LightmapResidencyError::InvalidDrainOutcome(format!(
                    "waiter {block} was admitted: a waiter is never offered"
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
        // Every waiter rides along uncharged: the shared drain never saw it.
        // A waiter is always ready and targeted, as an untargeted ready pair
        // is released; the ready map is in block order, so the list sorts.
        for &block in self.ready.keys() {
            if self.slots[block as usize].waiting {
                batch.waiters.push(block);
            }
        }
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
    /// deferred, or failed exactly once; a placed one installs in a later
    /// outcome, when its batch lands. Only resident, non-mandatory blocks may be
    /// evicted. The whole outcome is validated before any state changes.
    pub(crate) fn apply_outcome(
        &mut self,
        outcome: LightmapDrainOutcome,
    ) -> Result<(), LightmapResidencyError> {
        self.validate_outcome(&outcome)?;
        self.warn_growth(&outcome.pool);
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
            } else {
                self.mark_frame(block, FrameMarks::DEFERRED);
                self.counters.deferrals += 1;
            }
            self.ready.insert(block, prepared);
        }
        self.note_hold(outcome.held);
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
        self.in_flight_sent.clear();
        self.drain_outstanding = false;
        Ok(())
    }

    /// Tracks the level hold across outcomes: one outcome a frame, from the
    /// request drain that begins a hold to the drain that ends it. A hold
    /// that ends past [`HOLD_CEILING_FRAMES`] is logged and counted.
    fn note_hold(&mut self, held: bool) {
        if held {
            if !self.held {
                self.counters.holds += 1;
                self.hold_frames = 0;
            }
            self.hold_frames += 1;
            self.counters.held_drains += 1;
        } else if self.held {
            // This drain ended the hold: a repack's last copy slice, or a
            // growth's swap.
            self.hold_frames += 1;
            let frames = self.hold_frames;
            let counters = &mut self.counters;
            counters.longest_hold_frames = counters.longest_hold_frames.max(frames);
            if frames > HOLD_CEILING_FRAMES {
                counters.holds_past_ceiling += 1;
                log::warn!(
                    "[Lightmap streaming] A level hold lasted {frames} frames, past its \
                     {HOLD_CEILING_FRAMES}-frame ceiling: a repack plan, its copy slices or a \
                     pool growth took more drains than the ceiling allows"
                );
            }
            self.hold_frames = 0;
        }
        self.held = held;
    }

    /// The latest outcome held the level's pools still.
    #[cfg(test)]
    pub(crate) fn level_held(&self) -> bool {
        self.held
    }

    /// A growth is demand the pool's first generation did not hold. The renderer's
    /// pool knows no cell, so the warning is logged here, once per growth.
    fn warn_growth(&self, pools: &LightmapPoolReport) {
        for kind in PoolKind::ALL {
            if pools[kind].grew {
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
        self.drain_outstanding = false;
        let reset = std::mem::take(&mut self.in_flight_reset);
        if reset {
            // Owed again: what its slice sent goes back to unsent.
            for &block in self.reset.owe_again() {
                self.slots[block as usize].sent = None;
            }
        }
        // A reset batch's record is its slice. It also restores a sliced
        // block untargeted while the batch was out, which the reset's list no
        // longer holds; the reset owed again resends the rest, so nothing
        // queues as a delta.
        let mut sent = std::mem::take(&mut self.in_flight_sent);
        for &(block, before) in &sent {
            let slot = &mut self.slots[block as usize];
            slot.sent = before;
            if !reset && !slot.pending_delta {
                slot.pending_delta = true;
                self.pending_delta.push(block);
            }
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
        scratch.sort_unstable();
        self.in_drain.sort_unstable();
        if *scratch != self.in_drain {
            return invalid(
                "installed, placed, refused, deferred, and failed must account for every drained \
                 pair once"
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
