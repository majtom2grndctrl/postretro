//! Pairs the renderer's frame budget cut: held, oldest cut first, to ride
//! later batches uncharged ahead of new pairs.
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency, Streaming frame bounds)
//!
//! A mandatory or visible pair the renderer's drain budget did not reach
//! comes back owned, in the outcome's `cut` list. It keeps its permit and its
//! in-hand charge, is never offered to the shared drain again, and rides the
//! next batches in `LightmapDrainBatch::cut` in the order it was first cut,
//! each as its target slice and the stream's batches out allow. Cut again, it
//! keeps its place. A held outcome turns every cut pair into a hold waiter.
//! A band pair the budget cut is released, its permit and charge returned. A
//! cut pair demoted to the band while its batch was out is an ordinary band
//! pair from then on, never queued as cut.

use postretro_level_loader::{LightmapDrainBatch, LightmapDrainOutcome};

use super::*;

impl LightmapResidencyController {
    /// Moves every cut pair the batch may carry into it, oldest cut first:
    /// one whose block's target change waits on a later slice stays, and
    /// none rides while as many batches of placed pairs are out as may be.
    pub(super) fn carry_cut_pairs(&mut self, batch: &mut LightmapDrainBatch) {
        if self.placed_out.len() >= MAX_PLACED_BATCHES_OUT {
            return;
        }
        for index in 0..self.cut_queue.len() {
            let block = self.cut_queue[index];
            if self.waits_on_slice(block, None) {
                continue;
            }
            let prepared = self.ready.remove(&block).expect("a cut pair is ready");
            self.slots[block as usize].phase = BlockPhase::InDrain;
            self.in_drain.push(block);
            batch.ready.push(prepared);
            batch.cut.push(block);
        }
    }

    /// The outcome's verdicts on cut pairs, before its deferred list is
    /// filed: a cut pair that rode and came back without the cut mark, or
    /// any under a held outcome, ends its cut; a new cut joins the back of
    /// the queue in the outcome's order, unless a retarget demoted its block
    /// to the band while the batch was out: it is deferred, offered and
    /// charged again. Under a held outcome every queued pair, one this batch
    /// did not carry included, becomes a hold waiter.
    pub(super) fn apply_cuts(&mut self, outcome: &LightmapDrainOutcome) {
        if outcome.held {
            // The pairs this batch carried that wait the hold out, cut now or
            // before: the deferred list files each a waiter, unless its block
            // left. One demoted to the band is no cut pair.
            let slots = &self.slots;
            self.counters.cut_to_waiter += outcome
                .deferred
                .iter()
                .map(|prepared| prepared.block)
                .filter(|&block| {
                    let slot = &slots[block as usize];
                    cut_class(slot.target)
                        && (slot.cut_since.is_some() || outcome.cut.contains(&block))
                })
                .count() as u64;
        }
        for index in 0..self.in_drain.len() {
            let block = self.in_drain[index];
            if self.slots[block as usize].cut_since.is_some()
                && (outcome.held || !outcome.cut.contains(&block))
            {
                self.end_cut(block);
            }
        }
        for &block in &outcome.band_cut {
            self.release_in_hand(block);
            self.slots[block as usize].phase = BlockPhase::Absent;
            self.demand.recheck_if_held(block);
            self.mark_frame(block, FrameMarks::CUT);
            self.counters.band_cuts += 1;
        }
        if outcome.held {
            while let Some(&block) = self.cut_queue.front() {
                self.end_cut(block);
                let slot = &mut self.slots[block as usize];
                slot.waiting = true;
                self.counters.cut_to_waiter += 1;
                self.mark_frame(block, FrameMarks::HELD);
            }
            return;
        }
        let drains = self.counters.drains;
        for &block in &outcome.cut {
            let slot = &mut self.slots[block as usize];
            if !cut_class(slot.target) {
                // Released with the deferred list, its block gone; or demoted
                // to the band while the batch was out, an ordinary deferral.
                continue;
            }
            if slot.cut_since.is_some() {
                self.counters.cut_again += 1;
            } else {
                slot.cut_since = Some(drains);
                slot.cut_wait_logged = false;
                self.cut_queue.push_back(block);
                self.counters.cut_pairs += 1;
            }
        }
        self.note_cut_waits();
    }

    /// A cut pair placed, released, deferred for another cause, demoted to
    /// the band, or made a waiter: it leaves the queue, its wait recorded. A
    /// wait that passes the ceiling on the drain that ends it is logged and
    /// counted here, as the queue's walk no longer reaches it.
    pub(super) fn end_cut(&mut self, block: u32) {
        let Some(since) = self.slots[block as usize].cut_since else {
            return;
        };
        let wait = self.counters.drains.saturating_sub(since);
        self.note_cut_wait(block, wait);
        self.slots[block as usize].cut_since = None;
        if !self.beside {
            let counters = &mut self.counters;
            counters.longest_cut_wait_frames = counters
                .longest_cut_wait_frames
                .max(u32::try_from(wait).unwrap_or(u32::MAX));
        }
        if let Some(at) = self.cut_queue.iter().position(|&queued| queued == block) {
            self.cut_queue.remove(at);
        }
    }

    /// Logs and counts each queued cut pair's wait the first time it passes
    /// the wait ceiling, one batch a frame: a pair that never places is
    /// still reported.
    fn note_cut_waits(&mut self) {
        let drains = self.counters.drains;
        for index in 0..self.cut_queue.len() {
            let block = self.cut_queue[index];
            let since = self.slots[block as usize]
                .cut_since
                .expect("a queued pair is cut");
            self.note_cut_wait(block, drains.saturating_sub(since));
        }
    }

    /// Logs and counts `block`'s wait of `wait` drains once, the first time
    /// it passes the ceiling, unless the level streams beside the running
    /// one.
    fn note_cut_wait(&mut self, block: u32, wait: u64) {
        let slot = &mut self.slots[block as usize];
        if self.beside || wait <= u64::from(HOLD_CEILING_FRAMES) || slot.cut_wait_logged {
            return;
        }
        slot.cut_wait_logged = true;
        self.counters.cut_waits_past_ceiling += 1;
        log::warn!(
            "[Lightmap streaming] A frame-budget wait passed its \
             {HOLD_CEILING_FRAMES}-frame ceiling: block {block}'s pair, cut by the \
             renderer's drain budget, has waited {wait} frames"
        );
    }
}

/// Whether a pair of a block at `target` may be queued as cut: targeted,
/// mandatory or visible. A band pair the budget cuts is released, and one
/// demoted to the band is an ordinary band pair.
fn cut_class(target: Option<BlockTarget>) -> bool {
    target.is_some_and(|target| target.class != LightmapBlockClass::Band)
}
