//! A pool growth on the frame thread: asked by a mandatory install whose
//! room lies only past the pool's size, sized on the stream thread against
//! the held pool, created and zeroed on the upload thread's in-play lane,
//! spread into slices on the write stream, then swapped in. No drain waits
//! on either thread, but capture's synchronous path, which grows whole
//! (`gpu/growth/whole.rs`).
//!
//! A planned resize, a shrink or a regrow a caller asks for, takes the same
//! road from its generation on (`growth/resize.rs`).
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use std::collections::BTreeSet;

use super::PreparedShCluster;

mod awaited;
mod clearing;
mod counters;
mod drain;
mod lane;
#[cfg(test)]
pub(super) mod ledger;
mod phase;
mod reached;
mod resize;
mod retirement;
mod sizing;
mod spread_walk;

use counters::GrowthCounters;
#[cfg(test)]
use counters::SliceWalk;
pub(super) use lane::{GenerationLane, LaneEvent};
pub(super) use phase::GrowthRefusal;
use phase::{OpenGrowth, Phase};
use resize::ResizeState;
pub use resize::{ShPoolResize, ShPoolResizeEnd, ShPoolStep, ShPoolStepKind, ShPoolStepStage};
pub(super) use resize::{warn_dense_outgrown, warn_sparse_outgrown};
use retirement::PendingRetirement;
pub(super) use sizing::GrowthSize;
use spread_walk::SliceBounds;
pub(super) use spread_walk::SpreadCursor;

/// A slice's copy commands stop at the base landing bound's copies
/// (`SH_LANDING_BOUND`), a record larger than that alone: a slice bigger than
/// one drain lands would hold every later request behind it.
///
/// The most dense slots one slice copies, a node larger than it alone: at
/// most about 768 KiB of atlas texels at the six atlases a level with
/// direct compose holds (an 8×8 slot is 512 B in Rgba16Float, 64 B in
/// BC6H). Provisional, the owner's.
pub(super) const GROWTH_SLICE_SLOTS: u32 = 256;
/// The most sparse row bytes (entries, their offsets and tiles) one slice
/// copies, a row larger than it alone. Provisional.
pub(super) const GROWTH_SLICE_ROW_BYTES: u64 = 1 << 20;
/// The most node ordinals and sparse rows one slice walks, live or not:
/// what the frame thread's share of a growth costs, counted in records.
/// Provisional.
pub(super) const GROWTH_SLICE_WALK: u32 = 4096;
/// The most bytes one zeroing job on the upload thread writes, a dense layer
/// larger than it alone: the slice bound's GPU work. Provisional.
pub(super) const GROWTH_ZERO_BYTES: u64 = 8 << 20;

/// One level's pool growth.
pub(super) struct ShGrowth {
    pub(super) lane: GenerationLane,
    open: Option<OpenGrowth>,
    /// A swapped growth's waiters not yet tried, from the drain after the
    /// swap: each tries first in the drain that carries it, and until each
    /// has tried or is a mandatory target no more, no cluster asks a growth,
    /// whose sizing hold would keep it out of the hand-off. One the
    /// controller's in-hand cap or budget leaves out of a drain stays.
    charged: BTreeSet<u32>,
    /// The ask just made was deferred: its cluster waits, blocked, and asks
    /// again next drain.
    ask_deferred: bool,
    /// Mandatory clusters a retiring generation deferred, while one
    /// retires: each is deferred again until it drops, so no optional
    /// placement yields to one.
    retirement_deferred: BTreeSet<u32>,
    /// Slice requests sent and not landed: the next slice waits for the
    /// last one's landing, so slices never queue ahead of the landing bound.
    slices_out: u32,
    /// Swaps' retired generations whose fences wait for the requests sent
    /// before their swap to land.
    retirements: Vec<PendingRetirement>,
    /// The last slice landed: the swap is this drain's.
    swap_due: bool,
    /// Refusals not yet named in an outcome, by cluster.
    refusals: Vec<(u32, GrowthRefusal)>,
    /// The waiters a swap released, for the next drain's outcome: this one's,
    /// unless the swap came of a step taken outside a drain (`awaited.rs`).
    released: Vec<u32>,
    /// A swap ran this drain: the growth closes at its end.
    swapped: bool,
    /// The planned resizes a caller asks for (`growth/resize.rs`).
    resize: ResizeState,
    pub(super) counters: GrowthCounters,
    /// Clusters a test makes run short at the fit, mandatory and their
    /// victims spent, so they ask a growth wherever the drain stands.
    #[cfg(test)]
    pub(super) short: BTreeSet<u32>,
    #[cfg(test)]
    pub(super) slice_bound: (u32, u64, u32),
    /// A test's own copy bound for a slice, in place of the landing bound's.
    #[cfg(test)]
    pub(super) slice_copies: Option<u32>,
    /// The most slice requests out at once.
    #[cfg(test)]
    pub(super) most_slices_out: u32,
    /// The last size the stream thread returned, and each slice's walk.
    #[cfg(test)]
    pub(super) last_size: Option<GrowthSize>,
    #[cfg(test)]
    pub(super) slice_log: Vec<SliceWalk>,
    /// Compose copies each request of moves makes for its words.
    #[cfg(test)]
    pub(super) move_word_copies: Vec<usize>,
    /// Sizes made on the frame thread: capture's synchronous growth only.
    #[cfg(test)]
    pub(super) frame_sizings: u64,
}

impl Default for ShGrowth {
    fn default() -> Self {
        Self {
            lane: GenerationLane::new(GROWTH_ZERO_BYTES),
            open: None,
            charged: BTreeSet::new(),
            ask_deferred: false,
            retirement_deferred: BTreeSet::new(),
            slices_out: 0,
            retirements: Vec::new(),
            swap_due: false,
            refusals: Vec::new(),
            released: Vec::new(),
            swapped: false,
            resize: ResizeState::default(),
            counters: GrowthCounters::default(),
            #[cfg(test)]
            short: BTreeSet::new(),
            #[cfg(test)]
            slice_bound: (
                GROWTH_SLICE_SLOTS,
                GROWTH_SLICE_ROW_BYTES,
                GROWTH_SLICE_WALK,
            ),
            #[cfg(test)]
            slice_copies: None,
            #[cfg(test)]
            most_slices_out: 0,
            #[cfg(test)]
            last_size: None,
            #[cfg(test)]
            slice_log: Vec::new(),
            #[cfg(test)]
            move_word_copies: Vec::new(),
            #[cfg(test)]
            frame_sizings: 0,
        }
    }
}

impl ShGrowth {
    /// The sizing hold: from the ask's drain until the size returns, the
    /// pool holds still. Nothing places, evicts or grows, and no allocator,
    /// node slot or storage reference changes.
    pub(super) fn holds_pool(&self) -> bool {
        matches!(
            self.open.as_ref().map(|open| &open.phase),
            Some(Phase::Asked { .. } | Phase::Sizing { .. })
        )
    }

    /// The cluster waits for an open growth's swap: it rides each hand-off
    /// and places nothing until the drain after the swap.
    pub(super) fn is_waiter(&self, cluster_id: u32) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| open.waiters.contains(&cluster_id))
    }

    /// From the drain after a swap: its waiters still untried and still
    /// mandatory targets (`targets`, `mandatory`) stay charged, and those
    /// in `ready` move to its front, in their order, behind only the open
    /// placement the caller moves first. No cluster asks a growth until
    /// each has tried ([`Self::tried`]); one the hand-off left out defers
    /// every ask to a later drain.
    pub(super) fn begin_charged_drain(
        &mut self,
        ready: &mut [PreparedShCluster],
        targets: &BTreeSet<u32>,
        mandatory: impl Fn(u32) -> bool,
    ) {
        self.charged
            .retain(|&cluster_id| targets.contains(&cluster_id) && mandatory(cluster_id));
        if self.charged.is_empty() {
            return;
        }
        // Stable: charged clusters first, each group in its own order.
        let charged = &self.charged;
        ready.sort_by_key(|prepared| !charged.contains(&prepared.chunk.cluster_id));
    }

    /// `cluster_id` reached its try: returns whether it was charged.
    pub(super) fn tried(&mut self, cluster_id: u32) -> bool {
        self.charged.remove(&cluster_id)
    }

    /// `cluster_id`, charged, was held back before its try after all (an
    /// open placement or an undo): it stays charged.
    pub(super) fn untried(&mut self, cluster_id: u32) {
        self.charged.insert(cluster_id);
    }

    /// The ask just made was deferred, once: its cluster waits blocked.
    pub(super) fn take_ask_deferred(&mut self) -> bool {
        std::mem::take(&mut self.ask_deferred)
    }

    /// A swap's waiters still charged, ascending (tests).
    #[cfg(test)]
    pub(super) fn charged_waiters(&self) -> Vec<u32> {
        self.charged.iter().copied().collect()
    }

    /// Leave an ask deferred, as a drain cut short would (tests).
    #[cfg(test)]
    pub(super) fn set_ask_deferred(&mut self) {
        self.ask_deferred = true;
    }

    /// The open growth's waiters, ascending (tests).
    #[cfg(test)]
    pub(super) fn waiters(&self) -> Vec<u32> {
        self.open
            .as_ref()
            .map_or_else(Vec::new, |open| open.waiters.iter().copied().collect())
    }

    /// The open growth's last slice is out (tests).
    #[cfg(test)]
    pub(super) fn is_swapping(&self) -> bool {
        matches!(
            self.open.as_ref().map(|open| &open.phase),
            Some(Phase::Swapping)
        )
    }

    /// A swap's retired generation still waits for requests sent before the
    /// swap to land before its fence is armed (tests).
    #[cfg(test)]
    pub(super) fn retirement_pending(&self) -> bool {
        !self.retirements.is_empty()
    }

    /// Whether a generation is spreading or swapping: writes land in both.
    #[cfg(test)]
    pub(super) fn is_spreading(&self) -> bool {
        matches!(
            self.open.as_ref().map(|open| &open.phase),
            Some(Phase::Spreading { .. } | Phase::Swapping)
        )
    }

    /// Whether a generation has been asked of the upload thread and not
    /// handed over.
    #[cfg(test)]
    pub(super) fn is_creating(&self) -> bool {
        matches!(
            self.open.as_ref().map(|open| &open.phase),
            Some(Phase::Creating { .. })
        )
    }

    /// A growth refused under `cluster_id`, not yet named in an outcome.
    pub(super) fn has_refusal(&self, cluster_id: u32) -> bool {
        self.refusals
            .iter()
            .any(|&(refused, _)| refused == cluster_id)
    }

    /// A retiring generation deferred `cluster_id`, and one still retires.
    pub(super) fn retirement_deferred(&self, cluster_id: u32) -> bool {
        self.retirement_deferred.contains(&cluster_id)
    }

    pub(super) fn defer_behind_retirement(&mut self, cluster_id: u32) {
        self.retirement_deferred.insert(cluster_id);
    }

    pub(super) fn take_refusal(&mut self, cluster_id: u32) -> Option<GrowthRefusal> {
        let at = self
            .refusals
            .iter()
            .position(|&(refused, _)| refused == cluster_id)?;
        Some(self.refusals.swap_remove(at).1)
    }

    /// A size change is open or asked for, its swap is due, or its old
    /// generation has yet to drop: the drain has growth work.
    pub(super) fn has_work(&self) -> bool {
        self.open.is_some()
            || self.swap_due
            || !self.retirements.is_empty()
            || !self.refusals.is_empty()
            || !self.released.is_empty()
            || self.resize.has_work()
            || self.lane.has_out()
    }

    pub(super) fn is_awaited(&self) -> bool {
        self.resize.awaited
    }

    /// A slice landed; the last makes the swap due.
    pub(super) fn slice_landed(&mut self, last: bool) {
        self.slices_out = self.slices_out.saturating_sub(1);
        self.swap_due |= last;
    }

    /// Drop from the open growth's waiters every cluster no longer a
    /// mandatory target: demoted, it waits for no swap and is not charged
    /// after it, and tries to place as the optional work it is.
    fn prune_waiters(&mut self, targets: &BTreeSet<u32>, mandatory: &[u32]) {
        if let Some(open) = self.open.as_mut() {
            open.waiters.retain(|cluster_id| {
                targets.contains(cluster_id) && mandatory.binary_search(cluster_id).is_ok()
            });
        }
    }
}
