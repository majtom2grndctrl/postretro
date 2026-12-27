// A pool's shrink: its layout lands, its blocks copy into a smaller generation, and the swap makes that one live.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)
//
// The planning worker packs the pool's residents from scratch into the layers
// asked for (`shrink_layout`). If the mandatory and visible ones do not fit,
// nothing changes, and the hold ends there. Otherwise the band blocks it left
// out leave first, a fixed number a drain, the layout still offered and the
// level held for it. The drain that evicts the last of them lands the layout
// and asks for the generation, and from then on both generations hold the same
// items (`next_generation`). The level stays held to the swap, unless its
// `GrowthHold` copies beside the drains' installs.
//
// Every block changes address, so the block table has a second generation too.
// It starts with no entry resident and fills as blocks are copied or installed
// (`shrink_copy`). The live table goes on addressing the live pool, and the
// swap takes both second ones at once. The other pool does not move: the
// second table names it where it is.
//
// A shrink that began finishes. It drops only with its level's residency, at a
// from-empty reset, or when the caller could not build its generation.

use postretro_level_format::lightmap_pool::PoolKind;

use super::plan::EvictionReason;
use super::resize::{Misfit, PoolResize, ResizeRefusal};
use super::shrink_layout::NextGeneration;
use super::worker_plan::{PlanWork, PlannedChain};
use super::{JournalOp, LightmapPoolModel};

/// Blocks a drain evicts for a shrink's layout. A block costs about 0.6 µs of
/// frame-thread time, 1.04 µs at the worst measured, so a drain spends 77 µs
/// here, 133 µs at worst: under a quarter of the lightmap drain's time budget,
/// which a held drain has no pairs to spend on. The most a layout was measured
/// to leave out, 485 blocks, takes four drains of the hold's 24.
pub const SHRINK_EVICTIONS_PER_DRAIN: usize = 128;

/// A smaller pool generation: `to_layers + 1` array layers (the last is the
/// spare), every layer zeroed, and with it a second block table, no entry
/// resident ([`BlockTableEntry::Missing`](super::BlockTableEntry::Missing)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolShrink {
    pub from_layers: u32,
    pub to_layers: u32,
}

/// A shrink begun and not yet swapped.
#[derive(Debug)]
pub(super) struct Shrink {
    pub(super) kind: PoolKind,
    pub(super) shrink: PoolShrink,
    /// The caller offered the generation and its table, created and zeroed.
    pub(super) arrived: bool,
    /// The caller gave it up: the next drain drops it.
    abandoned: bool,
    pub(super) next: Box<NextGeneration>,
    /// Blocks of `next.queue` the slices have passed.
    pub(super) copied: usize,
    /// The slice that swaps is asked for.
    pub(super) swap_asked: bool,
}

/// What a drain let go of, kept for its undo until the next one starts.
#[derive(Debug)]
pub(super) enum Kept {
    /// The layout it landed, less the generation where that began, and the
    /// pool's misfit before.
    Landed(Box<PlannedChain>, Option<Misfit>),
    /// The shrink it dropped, and the pool's misfit before.
    Dropped(Box<Shrink>, Option<Misfit>),
    /// The generation it retired, in the place of the one now live.
    Swapped(Box<Shrink>),
}

impl LightmapPoolModel {
    /// `kind`'s shrink begun and not yet swapped.
    pub fn shrinking(&self, kind: PoolKind) -> Option<PoolShrink> {
        let open = self.resize.shrink.as_ref()?;
        (open.kind == kind).then_some(open.shrink)
    }

    /// Ask the planning worker to lay `kind`'s pool out in `layers`. Refused
    /// while the last such layout's misfit stands, or with no worker: a layout
    /// packed on the frame thread would be a hitch.
    pub(super) fn request_shrink(
        &mut self,
        kind: PoolKind,
        layers: u32,
    ) -> Result<(), ResizeRefusal> {
        if !self.plan_state.off_thread {
            return Err(ResizeRefusal::CannotBuild);
        }
        let misfit = self.resize.misfit[kind].is_some_and(|misfit| {
            layers <= misfit.layers && self.plan_state.demand_texels[kind] >= misfit.texels
        });
        if misfit {
            return Err(ResizeRefusal::DoesNotFit);
        }
        self.request_plan(PlanWork::Shrink {
            kind,
            to_layers: layers,
        });
        Ok(())
    }

    /// False while as many demanded texels stand as the last layout of a
    /// smaller `kind` pool had no room for: asked again, it would be refused.
    pub fn shrink_may_fit(&self, kind: PoolKind) -> bool {
        self.resize.misfit[kind].is_none_or(|misfit| {
            misfit.texels == 0 || self.plan_state.demand_texels[kind] < misfit.texels
        })
    }

    /// The blocks a drain evicts for a layout, for a test of small pools.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_shrink_evictions_per_drain(&mut self, blocks: usize) {
        assert!(blocks > 0, "a drain evicts at least one block");
        self.resize.evictions_per_drain = Some(blocks);
    }

    /// Whether `kind`'s ask for a layout in `layers` is permitted and stands.
    fn shrink_stands(&self, kind: PoolKind, layers: u32) -> bool {
        !self.resize.refused && self.resize.asked[kind] == Some(PoolResize::Shrink(layers))
    }

    /// Evict the next of the band blocks the offered layout leaves out, out of
    /// the live generation before there is a next one, which never holds them.
    /// Farthest lead first: an ask taken back part-way loses the least useful.
    /// Returns whether any are left for a later drain; none are for a layout
    /// that no longer stands or does not fit.
    fn evict_left_out(&mut self) -> bool {
        let limit = self
            .resize
            .evictions_per_drain
            .unwrap_or(SHRINK_EVICTIONS_PER_DRAIN);
        let layout = self.plan_state.offered_layout_mut();
        let (kind, layers, previous) = (layout.kind, layout.to_layers, layout.evicted);
        let left = layout.left_out.len() - previous;
        if left == 0 || !self.shrink_stands(kind, layers) {
            return false;
        }
        for at in (left.saturating_sub(limit)..left).rev() {
            let block = self.plan_state.offered_layout_mut().left_out[at];
            self.release(block, EvictionReason::Pressure);
        }
        self.plan_state.offered_layout_mut().evicted = previous + left.min(limit);
        self.journal.push(JournalOp::EvictLeftOut { previous });
        left > limit
    }

    /// Land the offered layout, once the blocks it leaves out are gone. It
    /// begins if it fits and its ask, permitted, still stands.
    pub(super) fn land_shrink(&mut self) {
        if self.evict_left_out() {
            return;
        }
        let mut chain = self.plan_state.take_offered();
        let layout = chain.shrink.as_mut().expect("the offered plan is a shrink");
        let kind = layout.kind;
        let misfit = self.resize.misfit[kind];
        if self.shrink_stands(kind, layout.to_layers) {
            let from_layers = self.pools[kind].layers;
            let shrink = PoolShrink {
                from_layers,
                to_layers: layout.to_layers,
            };
            match layout.next.take() {
                Some(next) => {
                    // Before the next generation is open: it never held them.
                    for &item in &layout.room_lost {
                        self.return_item_room(kind, item);
                    }
                    self.resize.misfit[kind] = None;
                    self.resize.shrink = Some(Box::new(Shrink {
                        kind,
                        shrink,
                        arrived: false,
                        abandoned: false,
                        next,
                        copied: 0,
                        swap_asked: false,
                    }));
                    self.pools[kind].texture_allocations += 1;
                    self.plan.pools[kind].shrink_request = Some(shrink);
                }
                None => {
                    self.set_misfit(kind, layout.to_layers);
                    self.plan.pools[kind].shrink_misfit = true;
                }
            }
        }
        self.resize.kept = Some(Kept::Landed(chain, misfit));
        self.journal.push(JournalOp::LandShrink);
    }

    fn set_misfit(&mut self, kind: PoolKind, layers: u32) {
        self.resize.misfit[kind] = Some(Misfit {
            layers,
            texels: self.plan_state.demand_texels[kind],
        });
    }

    /// Undo of [`JournalOp::LandShrink`]: the layout is offered again.
    pub(super) fn unland_shrink(&mut self) {
        let Some(Kept::Landed(mut chain, misfit)) = self.resize.kept.take() else {
            unreachable!("a landing keeps its layout");
        };
        let layout = chain.shrink.as_mut().expect("the landed plan is a shrink");
        let kind = layout.kind;
        self.resize.misfit[kind] = misfit;
        if let Some(open) = self.resize.shrink.take() {
            layout.next = Some(open.next);
            self.pools[kind].texture_allocations -= 1;
        }
        self.plan_state.untake_offered(chain);
    }

    /// The caller has the open shrink's generation and second table created.
    pub(super) fn shrink_arrived(&mut self) {
        self.open_shrink().arrived = true;
    }

    /// The caller gave the open shrink's generation up.
    pub(super) fn abandon_shrink(&mut self) {
        self.open_shrink().abandoned = true;
    }

    pub(super) fn open_shrink(&mut self) -> &mut Shrink {
        self.resize.shrink.as_mut().expect("a shrink is open")
    }

    /// A drain drops the shrink whose generation the caller gave up. The live
    /// pool is as it was; the ask waits as after a layout that did not fit.
    pub(super) fn drop_abandoned_shrink(&mut self) {
        let Some(open) = self.resize.shrink.as_ref().filter(|open| open.abandoned) else {
            return;
        };
        let (kind, layers) = (open.kind, open.shrink.to_layers);
        self.drop_shrink();
        self.set_misfit(kind, layers);
    }

    /// Drop the open shrink, if any, before its swap. Its ask stands.
    pub(super) fn drop_shrink(&mut self) {
        let Some(open) = self.resize.shrink.take() else {
            return;
        };
        self.plan.pools[open.kind].shrink_dropped = true;
        let misfit = self.resize.misfit[open.kind];
        self.resize.kept = Some(Kept::Dropped(open, misfit));
        self.journal.push(JournalOp::DropShrink);
    }

    /// Undo of [`JournalOp::DropShrink`].
    pub(super) fn undrop_shrink(&mut self) {
        let Some(Kept::Dropped(open, misfit)) = self.resize.kept.take() else {
            unreachable!("a drop keeps its shrink");
        };
        self.resize.misfit[open.kind] = misfit;
        self.resize.shrink = Some(open);
    }

    /// The smaller generation and the second table go live, the drain's own
    /// last slice having filled them.
    pub(super) fn swap_shrink_in_drain(&mut self) {
        let kind = self.open_shrink().kind;
        self.close_shrink_ask();
        let retired = self.swap_shrink();
        self.resize.kept = Some(Kept::Swapped(retired));
        self.plan.pools[kind].generation_shrunk = true;
        self.journal.push(JournalOp::SwapShrink);
    }

    /// The slice that swaps landed. Not part of any drain: an abort keeps it.
    pub(super) fn land_shrink_swap(&mut self) {
        let open = self.open_shrink();
        let done = PoolResize::Shrink(open.shrink.to_layers);
        let kind = open.kind;
        debug_assert!(open.swap_asked, "the last slice landed");
        if self.resize.asked[kind] == Some(done) {
            self.resize.asked[kind] = None;
        }
        let retired = self.swap_shrink();
        self.plan_state.retire(retired);
    }

    /// The open shrink's ask is done, unless another took its place.
    fn close_shrink_ask(&mut self) {
        let open = self.open_shrink();
        let (kind, done) = (open.kind, PoolResize::Shrink(open.shrink.to_layers));
        if self.resize.asked[kind] == Some(done) {
            self.close_ask(kind);
        }
    }

    /// Exchange the open shrink's pool and table with the live ones, in
    /// constant work, and return it holding those. The layout is new, so its
    /// compaction is unspent and every target without room may try again.
    fn swap_shrink(&mut self) -> Box<Shrink> {
        let mut open = self.resize.shrink.take().expect("a shrink is open");
        let live = &mut self.pools[open.kind];
        let next = &mut open.next.pool;
        next.texture_allocations = live.texture_allocations;
        next.max_layers = live.max_layers;
        next.roomless.note_freed();
        std::mem::swap(live, next);
        self.reset.swap_mirror(&mut open.next.table);
        self.resize.next_table_live = true;
        self.retiring[open.kind] = true;
        self.room_left[open.kind] = true;
        open
    }

    /// Undo of [`JournalOp::SwapShrink`].
    pub(super) fn unswap_shrink(&mut self) {
        let Some(Kept::Swapped(mut open)) = self.resize.kept.take() else {
            unreachable!("a swap keeps what it retired");
        };
        std::mem::swap(&mut self.pools[open.kind], &mut open.next.pool);
        self.reset.swap_mirror(&mut open.next.table);
        self.retiring[open.kind] = false;
        self.plan.pools[open.kind].generation_shrunk = false;
        self.resize.shrink = Some(open);
    }

    /// At a drain's start: what the last one kept for its undo goes, off the
    /// frame thread.
    pub(super) fn settle_shrink(&mut self) {
        match self.resize.kept.take() {
            Some(Kept::Landed(chain, _)) => self.plan_state.retire(chain),
            Some(Kept::Dropped(open, _) | Kept::Swapped(open)) => self.plan_state.retire(open),
            None => {}
        }
    }
}
