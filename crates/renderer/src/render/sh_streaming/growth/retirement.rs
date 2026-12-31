//! Generations leaving the pool off the frame thread: a swapped growth's
//! retired one behind its fence, and everything a reset or an unload drops.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::super::ShResidencyState;
use super::super::gpu::arm_retirement;
use super::resize::ResizeState;

/// A swapped growth's retired generation, its fence not yet armed: requests
/// sent before the swap named it as their target, and the last of them,
/// numbered `through` (`ShStream::requested`), has not landed.
pub(super) struct PendingRetirement {
    pub(super) through: u64,
    pub(super) complete: Arc<AtomicBool>,
}

impl ShResidencyState {
    /// Arm each swap's retirement fence once every request sent before its
    /// swap has landed, or a reset dropped it, after this drain's submit.
    pub(super) fn arm_landed_retirement(&mut self, queue: &crate::render::uploads::UploadQueue) {
        let stream = &self.stream;
        self.growth.retirements.retain(|pending| {
            let landed = stream.settled_through(pending.through);
            if landed {
                arm_retirement(queue, Arc::clone(&pending.complete));
            }
            !landed
        });
    }

    /// A generation reset, unload or level change: the open growth drops
    /// whole, waiting on nothing. A size still out is dropped when it
    /// returns (its receiver goes here); a generation asked for is dropped
    /// on arrival, off the frame thread; a spreading one, and every retired
    /// one, are dropped there too. The reset dropped every request out, so
    /// a retirement waiting on them is armed in this drain's growth step,
    /// after the reset, and its fence follows this drain's submit.
    ///
    /// A planned resize the reset stopped is asked for again: the pool keeps
    /// its size, so the caller's ask still stands.
    pub(in crate::render::sh_streaming) fn reset_growth(&mut self) {
        let open = self.growth.open.take();
        let resize = &mut self.growth.resize;
        if resize.asked.is_none() {
            resize.asked = open
                .and_then(|open| open.planned)
                .map(|planned| planned.asked);
        }
        resize.need_deferred = false;
        self.drop_move_scratch();
        self.growth.charged.clear();
        self.growth.ask_deferred = false;
        self.growth.retirement_deferred.clear();
        self.growth.slices_out = 0;
        self.growth.swap_due = false;
        self.growth.refusals.clear();
        self.growth.released.clear();
        self.growth.swapped = false;
        self.growth.lane.drop_growth();
        if let Some(pools) = self.gpu.as_mut()
            && let Some(spread) = pools.take_spread()
        {
            self.growth.lane.retire(Box::new(spread));
        }
    }

    /// [`Self::reset_growth`] for pools going back to what their load made:
    /// nothing the caller asked, refused or has yet to hear outlives it, and
    /// no retired generation is left. Those drop where this runs, not on the
    /// lane, which would make the next step wait for them.
    pub(in crate::render::sh_streaming) fn forget_growth(&mut self) {
        self.reset_growth();
        self.growth.resize = ResizeState::default();
        self.growth.retirements.clear();
        if let Some(pools) = self.gpu.as_mut() {
            drop(pools.take_every_generation_but_live());
        }
    }

    /// Every retired generation whose work completed goes off the frame
    /// thread to drop. With none left retiring, nothing waits behind one.
    pub(in crate::render::sh_streaming) fn retire_completed_generations(&mut self) {
        let Some(pools) = self.gpu.as_mut() else {
            return;
        };
        for leftovers in pools.take_completed_retirement() {
            self.growth.lane.retire(leftovers);
        }
        if pools.retiring_capacity_bytes() == 0 {
            // What waited behind it tries again before a planned resize may
            // begin.
            self.growth.resize.need_deferred |= !self.growth.retirement_deferred.is_empty();
            self.growth.retirement_deferred.clear();
        }
    }

    pub(in crate::render) fn growth_needs_uploads(&self) -> bool {
        self.growth.lane.needs_uploads()
    }

    /// Build and drop growth generations on the renderer's upload thread.
    pub(in crate::render) fn attach_growth_uploads(
        &mut self,
        uploads: crate::render::UploadSubmitter,
    ) {
        self.growth.lane.attach(uploads);
    }

    /// The level is left for good: no growth still queued is built.
    pub(in crate::render) fn leave_growths(&self) {
        self.growth.lane.leave();
    }
}

impl Drop for ShResidencyState {
    /// The level's state goes with its session: every generation but the
    /// live one, a spreading one and the retired ones, drops off the frame
    /// thread, with the lane.
    fn drop(&mut self) {
        if let Some(pools) = self.gpu.as_mut() {
            for leftovers in pools.take_every_generation_but_live() {
                self.growth.lane.retire(leftovers);
            }
        }
    }
}
