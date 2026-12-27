// Planned resizes of a level's lightmap pools as its caller asks for them: a compiled bound in, what the step would cost before it begins, and how it ended.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use postretro_level_format::lightmap_pool::streamed_pool_bytes;
use postretro_level_format::pool_window_cost::WindowedLightmapPools;
use postretro_render_cpu::lightmap_pool::{
    GrowthHold, PerPool, PoolKind, PoolResize, ResizeRefusal,
};

use super::{LightmapStreamState, StreamingPoolPlan};
use crate::render::UPLOAD_STAGING_BLOCK_BYTES;

/// A planned resize of one pool to the layers a compiled bound takes, as a
/// first generation is sized from it. The bound counts pool layers, as id 58
/// and id 63 do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightmapPoolResize {
    Shrink(u32),
    Regrow(u32),
}

/// How a planned resize ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightmapPoolResizeEnd {
    /// The pool is at the size asked, its old generation perhaps still
    /// retiring. The ask is closed.
    Done,
    /// The mandatory and visible blocks do not fit the smaller pool, now or
    /// when it was last asked to shrink so far, and are no fewer since.
    /// Nothing changed; the ask stands, and tries again once demand falls.
    DoesNotFit,
    /// The next generation could not be built, and is gone, or none can be: no
    /// thread is left to plan a shrink, or the last growth was given up. The
    /// live pool is as it was; the ask stands, as after [`Self::DoesNotFit`].
    Abandoned,
}

/// Why a pool would change size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightmapPoolStepCause {
    /// Pairs the level needs found no room. Goes ahead of any planned resize.
    NeedGrowth,
    Resize(LightmapPoolResize),
}

/// What one pool's next change of size would allocate, read before it creates
/// or copies anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LightmapPoolStep {
    pub cause: LightmapPoolStepCause,
    pub from_layers: u32,
    pub to_layers: u32,
    /// The next generation's textures, its spare layer included.
    pub generation_bytes: u64,
    /// The second block table a shrink fills; 0 for a growth or a regrow.
    pub table_bytes: u64,
    /// The most staging the upload thread adds to fill that table. The slices'
    /// own entries stage through the stream's warmed buffers.
    pub staging_bytes: u64,
    /// What retires at the swap and leaves once the GPU is done with it.
    pub retired_bytes: u64,
}

impl LightmapPoolStep {
    /// What the step holds, until its swap's old generation leaves, over what
    /// the pool holds now. Without its staging, which comes from the device's
    /// shared blocks: the fit guard counts those once, for every change.
    pub fn transient_bytes(&self) -> u64 {
        self.generation_bytes + self.table_bytes
    }
}

/// What the level's caller asked of its pools, and has yet to hear.
pub(super) struct PlannedResizes {
    /// What sizes a bound, and the array layers the device leaves a pool.
    sizing: WindowedLightmapPools,
    max_layers: u32,
    whole_map_bound: PerPool<u32>,
    asked: PerPool<Option<LightmapPoolResize>>,
    /// Its generation was given up; the model has yet to drop it.
    given_up: PerPool<bool>,
    ended: PerPool<Option<LightmapPoolResizeEnd>>,
    /// The ask that stands has ended once: the model refusing it, drain after
    /// drain, is no other end.
    answered: PerPool<bool>,
    /// The layers the last growth pairs needed left each pool at, until read.
    grown_to: PerPool<Option<u32>>,
    /// No shrink goes below these layers.
    least_layers: PerPool<u32>,
    /// The level's streaming declined: no drain is left to resize in.
    declined: bool,
}

impl PlannedResizes {
    pub(super) fn new(plan: &StreamingPoolPlan) -> Self {
        Self {
            sizing: plan.sizing,
            max_layers: plan.max_array_layers.saturating_sub(1),
            whole_map_bound: plan.whole_map_bound,
            asked: PerPool::default(),
            given_up: PerPool::default(),
            ended: PerPool::default(),
            answered: PerPool::default(),
            grown_to: PerPool::default(),
            least_layers: PerPool::default(),
            declined: false,
        }
    }

    pub(super) fn sizing(&self) -> WindowedLightmapPools {
        self.sizing
    }

    pub(super) fn decline(&mut self) {
        self.declined = true;
    }

    fn forget(&mut self) {
        self.asked = PerPool::default();
        self.given_up = PerPool::default();
        self.ended = PerPool::default();
        self.answered = PerPool::default();
        self.grown_to = PerPool::default();
        self.least_layers = PerPool::default();
        self.declined = false;
    }

    pub(super) fn note_given_up(&mut self, given_up: PerPool<bool>) {
        self.given_up = PerPool::from_fn(|kind| self.given_up[kind] || given_up[kind]);
    }

    fn end(&mut self, kind: PoolKind, end: LightmapPoolResizeEnd) {
        self.ended[kind] = Some(end);
        self.answered[kind] = true;
    }

    /// A bound past the device's layers sizes to them, or a pool at the limit
    /// would never meet its ask.
    fn layers(&self, kind: PoolKind, resize: LightmapPoolResize) -> PoolResize {
        let sized = |bound| self.sizing.layers_at(PerPool::both(bound))[kind].min(self.max_layers);
        match resize {
            LightmapPoolResize::Shrink(bound) => {
                PoolResize::Shrink(sized(bound).max(self.least_layers[kind]))
            }
            LightmapPoolResize::Regrow(bound) => PoolResize::Regrow(sized(bound)),
        }
    }
}

impl LightmapStreamState {
    pub(crate) fn may_resize(&self) -> bool {
        !self.resizes.declined
    }

    /// The level's own compiled bound, whatever its pools were first sized
    /// from.
    pub(crate) fn whole_map_bound(&self) -> PerPool<u32> {
        self.resizes.whole_map_bound
    }

    /// The layers that bound sizes each pool to on this device.
    pub(crate) fn whole_map_layers(&self) -> PerPool<u32> {
        let sized = self.resizes.sizing.layers_at(self.resizes.whole_map_bound);
        PerPool::from_fn(|kind| sized[kind].min(self.resizes.max_layers))
    }

    pub(crate) fn shrink_may_fit(&self, kind: PoolKind) -> bool {
        self.model.shrink_may_fit(kind)
    }

    /// Ask `resize` of `kind`'s pool, in place of any asked before; one begun
    /// finishes first. False, with nothing asked, for a pool the level lacks.
    pub(crate) fn ask_resize(&mut self, kind: PoolKind, resize: LightmapPoolResize) -> bool {
        let layers = self.resizes.layers(kind, resize);
        self.ask_layers(kind, resize, layers)
    }

    pub(super) fn ask_layers(
        &mut self,
        kind: PoolKind,
        resize: LightmapPoolResize,
        layers: PoolResize,
    ) -> bool {
        if self.pools[kind].is_none() {
            return false;
        }
        self.model.ask_resize(kind, layers);
        self.resizes.asked[kind] = Some(resize);
        self.resizes.ended[kind] = None;
        self.resizes.answered[kind] = false;
        true
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub(crate) fn asked_resize(&self, kind: PoolKind) -> Option<LightmapPoolResize> {
        self.resizes.asked[kind]
    }

    /// Take back what was asked of `kind`. False when it has begun: it
    /// finishes, and its end says so.
    pub(crate) fn withdraw_resize(&mut self, kind: PoolKind) -> bool {
        // Closed by a landing no drain has reported yet: it is done.
        let landed = self.resizes.asked[kind].is_some() && self.model.asked_resize(kind).is_none();
        if landed || !self.model.withdraw_resize(kind) {
            return false;
        }
        self.resizes.asked[kind] = None;
        true
    }

    pub(crate) fn permit_resize(&mut self, permitted: bool) {
        self.model.permit_resize(permitted);
    }

    /// Let go of all a caller asked of pools no batch has reached, resizes
    /// and growth holds alike, and of a decline: as the install left them.
    pub(crate) fn forget_requests(&mut self) {
        debug_assert!(self.is_as_installed(), "a drain could have begun one");
        for kind in PoolKind::ALL {
            self.model.withdraw_resize(kind);
        }
        self.model.permit_resize(true);
        self.model.permit_growth(true);
        self.model.hold_growth(GrowthHold::ThroughSwap);
        self.resizes.forget();
    }

    pub(crate) fn take_need_growth(&mut self) -> PerPool<Option<u32>> {
        std::mem::take(&mut self.resizes.grown_to)
    }

    /// Holds for each shrink asked from now on.
    pub(crate) fn shrink_no_lower_than(&mut self, layers: PerPool<u32>) {
        self.resizes.least_layers = layers;
    }

    pub(crate) fn take_resize_end(&mut self, kind: PoolKind) -> Option<LightmapPoolResizeEnd> {
        self.resizes.ended[kind].take()
    }

    /// `kind`'s next change of size, if one waits to begin: a growth sized
    /// for pairs that need it, else the resize asked for.
    pub(crate) fn next_step(&self, kind: PoolKind) -> Option<LightmapPoolStep> {
        let live = &self.pools[kind].as_ref()?.live;
        let from_layers = self.model.live_layers(kind);
        let (cause, to_layers) = match self.model.sized_growths()[kind] {
            Some(growth) => (LightmapPoolStepCause::NeedGrowth, growth.to_layers),
            None => {
                let begun =
                    self.model.growing(kind).is_some() || self.model.shrinking(kind).is_some();
                let resize = self.resizes.asked[kind].filter(|_| !begun)?;
                let to = match self.model.asked_resize(kind)? {
                    PoolResize::Shrink(to) => Some(to).filter(|&to| to < from_layers),
                    PoolResize::Regrow(to) => Some(to).filter(|&to| to > from_layers),
                };
                (LightmapPoolStepCause::Resize(resize), to?)
            }
        };
        let table_bytes = match to_layers < from_layers {
            true => self.table.size(),
            false => 0,
        };
        Some(LightmapPoolStep {
            cause,
            from_layers,
            to_layers,
            generation_bytes: streamed_pool_bytes(to_layers, self.resizes.sizing.layer_bytes[kind]),
            table_bytes,
            staging_bytes: table_bytes.next_multiple_of(UPLOAD_STAGING_BLOCK_BYTES),
            retired_bytes: live.bytes() + table_bytes,
        })
    }

    /// Once nothing can fail the drain: how each resize it ended did.
    /// `from_empty`: a new controller's reset let go of whatever was open, and
    /// every ask still standing begins again.
    pub(super) fn note_resize_ends(&mut self, from_empty: bool) {
        for kind in PoolKind::ALL {
            let report = &self.model.plan().report[kind];
            if report.grew {
                self.resizes.grown_to[kind] = Some(report.layers);
            }
            let pool = &self.model.plan().pools[kind];
            let resizes = &mut self.resizes;
            let dropped = pool.growth_dropped || pool.shrink_dropped;
            let given_up = dropped && std::mem::take(&mut resizes.given_up[kind]);
            if given_up && !from_empty {
                resizes.end(kind, LightmapPoolResizeEnd::Abandoned);
            }
            if pool.shrink_misfit {
                resizes.end(kind, LightmapPoolResizeEnd::DoesNotFit);
            }
            if let (Some(refusal), false) = (pool.resize_refused, resizes.answered[kind]) {
                resizes.end(
                    kind,
                    match refusal {
                        ResizeRefusal::DoesNotFit => LightmapPoolResizeEnd::DoesNotFit,
                        ResizeRefusal::CannotBuild => LightmapPoolResizeEnd::Abandoned,
                    },
                );
            }
            if resizes.asked[kind].is_some() && self.model.asked_resize(kind).is_none() {
                resizes.asked[kind] = None;
                resizes.end(kind, LightmapPoolResizeEnd::Done);
            }
        }
    }
}
