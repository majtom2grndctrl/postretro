//! A pool's planned resizes: what a caller asks for, when one may begin, what
//! its next step costs, and how it ended.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool; Seam windows)
//!
//! The caller names a bound the level's compiler wrote; nothing here picks
//! one. An ask costs nothing and holds nothing until it begins, and it begins
//! only with no other size change open and the last one's old generation
//! dropped. A growth that mandatory work needs goes ahead of it. A shrink
//! first clears the pool past its new size (`clearing.rs`); from there it
//! copies and swaps as a growth does. A regrow copies at once.

use postretro_level_format::sh_pool_size::{
    ShPoolBound, ShPoolLayers, ShPoolMap, ShPoolPlan, plan_sh_pool,
};

use super::super::gpu::{GrowthPlan, StreamingGpuPools, sh_pool_limits};
use super::super::pool_demand::PoolCap;
use super::super::*;
use super::clearing::ClearCursor;
use super::phase::{OpenGrowth, Phase};
use super::reached::Reached;

/// A planned resize a caller asks of a level's streamed SH pools: every
/// family to the size the bound gives it, in one step. A shrink enlarges no
/// family and a regrow reduces none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShPoolResize {
    Shrink(ShPoolBound),
    Regrow(ShPoolBound),
}

impl ShPoolResize {
    fn bound(&self) -> &ShPoolBound {
        let (Self::Shrink(bound) | Self::Regrow(bound)) = self;
        bound
    }

    pub(super) fn kind(&self) -> ShPoolStepKind {
        match self {
            Self::Shrink(_) => ShPoolStepKind::Shrink,
            Self::Regrow(_) => ShPoolStepKind::Regrow,
        }
    }
}

/// How the last planned resize ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShPoolResizeEnd {
    /// The pools stand at the asked size, and the old generation has dropped.
    Done,
    /// What current demand holds found no room at the shrink's size with
    /// every optional resident gone. The pools keep their size, and the same
    /// ask ends the same way until demand falls: what `held` reads now is
    /// what did not fit.
    DoesNotFit,
    /// Its generation could not be created. The pools keep their size.
    Abandoned,
}

/// Why the pools change size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShPoolStepKind {
    /// A growth for mandatory work the pools had no room for.
    Need,
    Shrink,
    Regrow,
}

/// How far a size change has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShPoolStepStage {
    /// Nothing is created or moved.
    Waiting,
    /// A shrink moves what demand holds below its new size, having created
    /// no generation. It stays here while it may not create one.
    Clearing,
    /// Its generation is created, filled, or due to swap in.
    Copying,
    /// Swapped in; the old generation has yet to drop.
    Retiring,
}

/// The one size change a level's streamed SH pools stand in, or wait to begin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShPoolStep {
    pub kind: ShPoolStepKind,
    pub stage: ShPoolStepStage,
    /// Bytes it creates: held beside the old generation until that drops.
    pub added_bytes: u64,
    /// Bytes of the old generation it lets go of at its end.
    pub freed_bytes: u64,
}

/// What a size change creates and lets go of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct StepBytes {
    pub(super) added: u64,
    pub(super) freed: u64,
}

impl StepBytes {
    pub(super) fn at(self, kind: ShPoolStepKind, stage: ShPoolStepStage) -> ShPoolStep {
        ShPoolStep {
            kind,
            stage,
            added_bytes: self.added,
            freed_bytes: self.freed,
        }
    }
}

/// The planned part of an open size change.
#[derive(Debug)]
pub(super) struct PlannedStep {
    pub(super) asked: ShPoolResize,
    /// A shrink's new sizes, which no new range passes until its swap.
    pub(super) cap: Option<PoolCap>,
}

/// The caller's side of a level's resizes.
#[derive(Debug, Default)]
pub(super) struct ResizeState {
    /// Asked for and not begun.
    pub(super) asked: Option<ShPoolResize>,
    /// The caller lets no planned resize take its next step.
    pub(super) resizes_refused: bool,
    /// The caller lets no growth create its generation.
    pub(super) growths_refused: bool,
    /// The running level's mandatory work waits on this level's open size
    /// change: it moves on whatever that level left of the frame.
    pub(super) awaited: bool,
    /// The size a growth for mandatory work reaches without a warning.
    pub(super) expected: Option<ShPoolPlan>,
    /// Mandatory work was told to ask its growth again: it asks before a
    /// planned resize begins.
    pub(super) need_deferred: bool,
    /// The change that swapped in, until its old generation drops.
    pub(super) retiring: Option<ShPoolStep>,
    pub(super) ended: Option<ShPoolResizeEnd>,
    /// The pools came to stand at a planned size, and no drain has told the
    /// controller yet.
    pub(super) resized: bool,
    pub(super) reached: Reached,
}

impl ResizeState {
    pub(super) fn has_work(&self) -> bool {
        self.asked.is_some() || self.retiring.is_some()
    }
}

impl ShResidencyState {
    /// Ask for a planned resize, in place of one that has created nothing
    /// yet. One past that finishes first. Refused when the bound does not
    /// name exactly the level's families, or no device could hold it.
    pub(in crate::render) fn ask_pool_resize(
        &mut self,
        resize: ShPoolResize,
    ) -> Result<(), ShResidencyDrainError> {
        self.plan_resize(&resize)?;
        self.withdraw_pool_resize();
        self.growth.resize.ended = None;
        self.growth.resize.asked = Some(resize);
        Ok(())
    }

    /// The planned resize asked for and not done: the latest ask, or else the
    /// one under way.
    #[cfg(any(test, feature = "test-seams"))]
    pub(in crate::render) fn asked_pool_resize(&self) -> Option<&ShPoolResize> {
        self.growth.resize.asked.as_ref().or_else(|| {
            let planned = self.growth.open.as_ref()?.planned.as_ref()?;
            Some(&planned.asked)
        })
    }

    /// Take back the planned resize asked for. One still clearing stops where
    /// it stands, having created nothing. False when one has asked for its
    /// generation: that one finishes.
    pub(in crate::render) fn withdraw_pool_resize(&mut self) -> bool {
        self.growth.resize.asked = None;
        if self.resize_created_nothing() {
            self.stop_planned_resize(None);
        }
        self.growth
            .open
            .as_ref()
            .is_none_or(|open| open.planned.is_none())
    }

    /// Whether planned resizes may take their next step, until said
    /// otherwise: read before one begins, and again before it creates its
    /// generation. Permitted by default, and apart from
    /// [`Self::permit_pool_growth`]: needed growth goes first.
    pub(in crate::render) fn permit_pool_resize(&mut self, permitted: bool) {
        self.growth.resize.resizes_refused = !permitted;
    }

    /// Whether a growth mandatory work needs may create its generation, until
    /// said otherwise. Refused, it waits sized, holding nothing: what fits
    /// goes on placing, and its waiters do not ask again.
    pub(in crate::render) fn permit_pool_growth(&mut self, permitted: bool) {
        self.growth.resize.growths_refused = !permitted;
    }

    /// The size a growth mandatory work needs reaches without a warning: a
    /// pool that stands below its level's own bound on purpose. `None` warns
    /// of every such growth.
    pub(in crate::render) fn expect_pool_growth_within(
        &mut self,
        bound: Option<ShPoolBound>,
    ) -> Result<(), ShResidencyDrainError> {
        self.growth.resize.expected = bound.map(|bound| self.sized(&bound)).transpose()?;
        Ok(())
    }

    /// The size change under way, or else the one that waits to begin. `None`
    /// with none, and while a growth's size is still being worked out.
    pub(in crate::render) fn pool_step(&self) -> Option<ShPoolStep> {
        if self.growth.resize.retiring.is_some() {
            return self.growth.resize.retiring;
        }
        let Some(open) = self.growth.open.as_ref() else {
            let resize = self.growth.resize.asked.as_ref()?;
            let plan = self
                .plan_resize(resize)
                .ok()
                .filter(|plan| !plan.is_empty())?;
            let bytes = self.step_bytes(resize.kind(), &plan).ok()?;
            return Some(bytes.at(resize.kind(), ShPoolStepStage::Waiting));
        };
        let kind = open.kind();
        let stage = match &open.phase {
            Phase::Asked { .. } | Phase::Sizing { .. } => return None,
            Phase::Clearing { .. } => ShPoolStepStage::Clearing,
            Phase::Creating {
                requested: false, ..
            } if kind == ShPoolStepKind::Shrink => ShPoolStepStage::Clearing,
            Phase::Creating {
                requested: false, ..
            } => ShPoolStepStage::Waiting,
            Phase::Creating { .. } | Phase::Spreading { .. } | Phase::Swapping => {
                ShPoolStepStage::Copying
            }
        };
        Some(open.bytes?.at(kind, stage))
    }

    /// The bound whose pool holds every record of the level once.
    #[cfg(test)]
    pub(in crate::render) fn whole_bound(&self) -> ShPoolBound {
        let (_, map) = self.pools_and_map().expect("the pools exist");
        ShPoolBound {
            dense_slots: map.dense_slots,
            sparse: map
                .families
                .iter()
                .map(|family| (family.section_id, family.whole))
                .collect(),
        }
    }

    /// The creation jobs still to fail with their generation made.
    #[cfg(test)]
    pub(in crate::render) fn built_creations_to_fail(&mut self) -> &mut u32 {
        &mut self.growth.lane.fail_built_creations
    }

    /// How the last planned resize ended, once.
    pub(in crate::render) fn take_pool_resize_end(&mut self) -> Option<ShPoolResizeEnd> {
        self.growth.resize.ended.take()
    }

    /// Whether a planned resize came to stand since the last drain told so.
    /// It ends with the growth's work, so a drain reads it whatever is left.
    pub(in crate::render::sh_streaming) fn take_pool_resized(&mut self) -> bool {
        std::mem::take(&mut self.growth.resize.resized)
    }

    /// What the pools hold now, in a bound's units: demand, and any optional
    /// clusters beside it. As a shrink ends `DoesNotFit` it is demand, and any
    /// cluster no frame's compose made sampleable.
    pub(in crate::render) fn held_storage(&self) -> ShPoolBound {
        let families = self.pool_map.iter().flat_map(|map| &map.families);
        ShPoolBound {
            dense_slots: self.dense_slots.live_units(),
            sparse: families
                .map(|family| {
                    let held = self
                        .sparse_pools
                        .get(&family.section_id)
                        .map_or((0, 0), |pool| {
                            (pool.entries.live_units(), pool.tiles.live_units())
                        });
                    (family.section_id, held)
                })
                .collect(),
        }
    }

    /// The pool `bound` sizes, as the level's first pool was sized, in the
    /// session's layers.
    fn sized(&self, bound: &ShPoolBound) -> Result<ShPoolPlan, ShResidencyDrainError> {
        let (pools, map) = self.pools_and_map()?;
        let layers = ShPoolLayers::Session(pools.shape);
        Ok(plan_sh_pool(
            map,
            bound,
            layers,
            &sh_pool_limits(pools.limits()),
        )?)
    }

    /// What `resize` changes.
    fn plan_resize(&self, resize: &ShPoolResize) -> Result<GrowthPlan, ShResidencyDrainError> {
        let shrinks = matches!(resize, ShPoolResize::Shrink(_));
        let mut sized = self.sized(resize.bound())?;
        if shrinks {
            sized = self.raised_to_least(sized)?;
        }
        let (pools, _) = self.pools_and_map()?;
        Ok(pools.resize_plan(&sized, shrinks))
    }

    fn pools_and_map(&self) -> Result<(&StreamingGpuPools, &ShPoolMap), ShResidencyDrainError> {
        self.gpu
            .as_ref()
            .zip(self.pool_map.as_ref())
            .ok_or(ShResidencyDrainError::GpuCapacity {
                reason: "a streamed SH resize was asked for before the pools exist",
            })
    }

    /// What `plan` creates and replaces. A shrink's moves may bounce through
    /// scratch too, dropped once the pool is clear.
    pub(super) fn step_bytes(
        &self,
        kind: ShPoolStepKind,
        plan: &GrowthPlan,
    ) -> Result<StepBytes, ShResidencyDrainError> {
        let (pools, _) = self.pools_and_map()?;
        let scratch = if kind == ShPoolStepKind::Shrink {
            pools.move_scratch_bytes(plan)
        } else {
            0
        };
        Ok(StepBytes {
            added: pools.plan_bytes(plan)? + scratch,
            freed: pools.plan_bytes(&pools.replaced_by(plan))? + scratch,
        })
    }

    /// Whether every size change so far is over: nothing open, landing,
    /// retiring or dropping, and no cluster a swap or a refusal still owes an
    /// answer.
    fn resizes_settled(&self) -> bool {
        let growth = &self.growth;
        growth.open.is_none()
            && !growth.swapped
            && growth.slices_out == 0
            && growth.charged.is_empty()
            && growth.released.is_empty()
            && growth.refusals.is_empty()
            && self.old_generations_gone()
            && !growth.lane.has_out()
    }

    /// No retired generation is left on the device.
    fn old_generations_gone(&self) -> bool {
        self.growth.retirements.is_empty()
            && !self.growth.lane.is_dropping()
            && self
                .gpu
                .as_ref()
                .is_none_or(|pools| pools.retiring_capacity_bytes() == 0)
    }

    /// The asked resize begins, if it may. One that changes nothing is done,
    /// permitted or not: a caller that weighs it finds no step to permit.
    pub(super) fn begin_asked_resize(&mut self) -> Result<(), ShResidencyDrainError> {
        // Mandatory work told to wait and ask again asks in this drain.
        let need_first = std::mem::take(&mut self.growth.resize.need_deferred);
        if need_first || self.grows_whole() || self.clearing() || !self.resizes_settled() {
            return Ok(());
        }
        let Some(asked) = self.growth.resize.asked.clone() else {
            return Ok(());
        };
        let plan = self.plan_resize(&asked)?;
        if plan.is_empty() {
            self.growth.resize.asked = None;
            self.growth.resize.ended = Some(ShPoolResizeEnd::Done);
            return Ok(());
        }
        if self.growth.resize.resizes_refused {
            return Ok(());
        }
        self.growth.resize.asked = None;
        let kind = asked.kind();
        let bytes = Some(self.step_bytes(kind, &plan)?);
        let (phase, cap) = if kind == ShPoolStepKind::Shrink {
            let cap = self.gpu.as_ref().map(|pools| pools.cap_of(&plan));
            let cursor = ClearCursor::new(plan, self.stream.requested());
            (Phase::Clearing { cursor }, cap)
        } else {
            let phase = Phase::Creating {
                plan,
                requested: false,
            };
            (phase, None)
        };
        self.growth.open = Some(OpenGrowth {
            askers: BTreeSet::new(),
            waiters: BTreeSet::new(),
            phase,
            drains: 0,
            planned: Some(PlannedStep { asked, cap }),
            bytes,
        });
        Ok(())
    }

    /// End the open planned resize with nothing of it made: its cap lifts, and
    /// the mandatory work that waited on it asks again as it fails.
    pub(super) fn stop_planned_resize(&mut self, ended: Option<ShPoolResizeEnd>) {
        debug_assert!(
            self.growth
                .open
                .as_ref()
                .is_some_and(|open| open.planned.is_some()),
            "a planned resize is open"
        );
        // What waited on it asks before another planned resize begins.
        self.growth.resize.need_deferred |= self
            .growth
            .open
            .take()
            .is_some_and(|open| !open.waiters.is_empty());
        if ended.is_some() {
            self.growth.resize.ended = ended;
        }
        self.drop_move_scratch();
    }

    /// The caller permits the open size change to create its generation, and
    /// no planned resize's old one is left: the two are never held at once.
    pub(super) fn may_create_generation(&self) -> bool {
        let resize = &self.growth.resize;
        if resize
            .retiring
            .is_some_and(|step| step.kind != ShPoolStepKind::Need)
        {
            return false;
        }
        match self.growth.open.as_ref().map(OpenGrowth::kind) {
            Some(ShPoolStepKind::Need) => !resize.growths_refused,
            _ => !resize.resizes_refused,
        }
    }

    /// A planned resize the caller holds back before its generation, with
    /// mandatory work waiting on it, goes back to being asked for: the work
    /// asks its growth first. Returns whether it did.
    pub(super) fn give_way_to_need(&mut self) -> bool {
        if !self.growth.resize.resizes_refused || !self.resize_created_nothing() {
            return false;
        }
        let Some(open) = self.growth.open.as_ref() else {
            return false;
        };
        let Some(planned) = open.planned.as_ref().filter(|_| !open.waiters.is_empty()) else {
            return false;
        };
        let asked = planned.asked.clone();
        self.growth.resize.asked.get_or_insert(asked);
        self.stop_planned_resize(None);
        true
    }

    /// A planned resize is open and has asked for no generation.
    fn resize_created_nothing(&self) -> bool {
        self.growth.open.as_ref().is_some_and(|open| {
            open.planned.is_some()
                && matches!(
                    open.phase,
                    Phase::Clearing { .. }
                        | Phase::Creating {
                            requested: false,
                            ..
                        }
                )
        })
    }

    /// The last swap's old generation is off the device: its step is over.
    pub(super) fn note_retired_step(&mut self) {
        let Some(step) = self.growth.resize.retiring else {
            return;
        };
        if self.old_generations_gone() {
            self.growth.resize.retiring = None;
            if step.kind != ShPoolStepKind::Need {
                self.growth.resize.ended = Some(ShPoolResizeEnd::Done);
                self.growth.resize.resized = true;
            }
        }
    }

    /// What a shrink's moves bounced through drops off the frame thread.
    pub(super) fn drop_move_scratch(&mut self) {
        if let Some(scratch) = self
            .gpu
            .as_mut()
            .and_then(|pools| pools.take_move_scratch())
        {
            self.growth.lane.retire(Box::new(scratch));
        }
    }
}

impl super::ShGrowth {
    /// The sizes an open shrink lets nothing new pass.
    pub(in crate::render::sh_streaming) fn cap(&self) -> Option<&PoolCap> {
        self.open.as_ref()?.planned.as_ref()?.cap.as_ref()
    }
}

/// The mandatory demand outgrew a pool, once per growth: the pool held less
/// than it had to. Within `expected`, a size the pool stands below on
/// purpose, that is no surprise.
pub(super) fn warn_of_growth(
    pools: &StreamingGpuPools,
    plan: &GrowthPlan,
    expected: Option<&ShPoolPlan>,
) {
    let expected = expected.map(|sized| pools.resize_plan(sized, false));
    if expected.as_ref().is_some_and(|expected| {
        let dense = plan.dense.is_none_or(|shape| {
            expected
                .dense
                .is_some_and(|expected| shape.slots <= expected.slots)
        });
        dense
            && plan.sparse.iter().all(|(section_id, size)| {
                expected
                    .sparse
                    .get(section_id)
                    .is_some_and(|expected| size.0 <= expected.0 && size.1 <= expected.1)
            })
    }) {
        return;
    }
    let live = pools.replaced_by(plan);
    if let (Some(live), Some(next)) = (live.dense, plan.dense) {
        warn_dense_outgrown(live.layers, next.layers);
    }
    for (&section_id, &next) in &plan.sparse {
        if let Some(&live) = live.sparse.get(&section_id) {
            warn_sparse_outgrown(section_id, live, next);
        }
    }
}

pub(in crate::render::sh_streaming) fn warn_dense_outgrown(live: u32, next: u32) {
    log::warn!(
        "[SH streaming] mandatory demand outgrew the SH dense pool: {live} -> {next} layers"
    );
}

pub(in crate::render::sh_streaming) fn warn_sparse_outgrown(
    section_id: u32,
    live: (u32, u32),
    next: (u32, u32),
) {
    log::warn!(
        "[SH streaming] mandatory demand outgrew the SH sparse id-{section_id} pool: {live:?} -> \
         {next:?} (entries, f16 tiles)"
    );
}
