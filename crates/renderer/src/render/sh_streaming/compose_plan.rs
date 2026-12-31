//! GPU-free trigger, staleness, and retry planning for streamed SH compose.
//! See: context/lib/rendering_pipeline.md §4 "Sampled-row compose"

use postretro_render_cpu::frame_uniforms::LightTermMask;

use super::compose_staleness::{PassStaleness, PassTriggers};
use super::light_rows::{DirectLightRows, WeightSnapshot};
use super::{AnimatedDirectShDebugOverride, DirectShDebugOverride, RowBitSet};
use crate::render::mover_channel::MoverChannelRows;
use postretro_level_format::sh_held_compose::RowPassRoom;

/// The three streamed passes in their required encode order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ComposePass {
    Indirect,
    StaticDirect,
    AnimatedDirect,
}

/// One row's membership in one pass's change sources.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct PassMembership {
    pub(super) resident: bool,
    /// An animated light's curve moves the row: its installed sparse row
    /// carries at least one CSR entry in the pass's own section, or the mover
    /// channel gates an animated light there. Pass A runs no curve, so none
    /// of its rows contribute; a weight change names its rows itself.
    pub(super) contributing: bool,
}

/// A row's membership in every pass, as of the frame being planned.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct RowMembership {
    pub(super) indirect: PassMembership,
    pub(super) static_direct: PassMembership,
    pub(super) animated_direct: PassMembership,
}

/// Input values that force a full-resident repair when they change.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ComposeControlSnapshot {
    pub(super) light_term_mask: LightTermMask,
    pub(super) promotion_override: DirectShDebugOverride,
    pub(super) animated_override: AnimatedDirectShDebugOverride,
}

/// One logical frame's complete planner input.
pub(super) struct ComposePlannerFrame<'a> {
    /// False when no command encoder can record compose this frame. Input
    /// changes are still observed so gated rows become stale for a later frame.
    pub(super) records_compose: bool,
    /// Exactness/debug bypass: compose every resident row in every pass.
    pub(super) force_full_resident: bool,
    pub(super) gated_rows: &'a [u32],
    /// Current membership of every row whose residency or contribution may
    /// have changed since the previous plan. Rows may repeat or be unchanged.
    pub(super) membership_changes: &'a [(u32, RowMembership)],
    pub(super) indirect_active: bool,
    pub(super) animated_direct_active: bool,
    /// Exact f32 values uploaded by Pass A, after cache-layer zeroing.
    pub(super) effective_static_weights: &'a [f32],
    /// Exact complementary promotion scales uploaded by Pass B.
    pub(super) effective_animated_weights: &'a [f32],
    /// The rows each of those weights reaches.
    pub(super) light_rows: &'a DirectLightRows,
    pub(super) controls: ComposeControlSnapshot,
    /// Mover state lighting: slots whose t′ moved since the last planned
    /// frame, and the rows each slot's entries sit in per direct pass. Only
    /// mover state fires this trigger; a light or weight change never does.
    pub(super) mover_changes: &'a [u32],
    pub(super) mover_rows: &'a MoverChannelRows,
    /// Rows no pass composes this frame, pending or stale; `None` in play.
    pub(super) deferred: Option<&'a RowBitSet>,
    /// Plan pending rows alone, and leave a full repair owed: no frame samples
    /// the set yet, so a row stale by anything but a weight
    /// ([`StreamedComposePlanner::take_reweighed_rows`]) waits for one that does.
    pub(super) pending_only: bool,
}

/// What one frame lets every pass plan.
#[derive(Clone, Copy)]
pub(super) struct PlanScope<'a> {
    pub(super) gated: &'a [u32],
    pub(super) force_full_resident: bool,
    pub(super) deferred: Option<&'a RowBitSet>,
    pub(super) pending_only: bool,
}

/// Work for one pass. State changes only when this plan is committed after a
/// successful encode.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ComposePassPlan {
    pub(super) pass: ComposePass,
    pub(super) rows: Vec<u32>,
    /// Planner generation the rows become current at when committed.
    pub(super) generation: u64,
    pub(super) lagged_rows: usize,
    pub(super) full_repair: bool,
}

impl ComposePassPlan {
    #[cfg(test)]
    pub(super) fn pass(&self) -> ComposePass {
        self.pass
    }

    pub(super) fn rows(&self) -> &[u32] {
        &self.rows
    }

    pub(super) fn lagged_rows(&self) -> usize {
        self.lagged_rows
    }

    #[cfg(test)]
    pub(super) fn full_repair(&self) -> bool {
        self.full_repair
    }

    #[cfg(test)]
    pub(super) fn test_plan(pass: ComposePass, rows: Vec<u32>, lagged_rows: usize) -> Self {
        Self {
            pass,
            rows,
            generation: 0,
            lagged_rows,
            full_repair: false,
        }
    }

    fn empty(pass: ComposePass) -> Self {
        Self {
            pass,
            rows: Vec::new(),
            generation: 0,
            lagged_rows: 0,
            full_repair: false,
        }
    }

    pub(super) fn reset(&mut self, pass: ComposePass, generation: u64, full_repair: bool) {
        self.pass = pass;
        self.rows.clear();
        self.generation = generation;
        self.lagged_rows = 0;
        self.full_repair = full_repair;
    }
}

/// Current-frame work in encode order. Pass B is planned after Pass A and is
/// guaranteed to contain every row Pass A rewrites that Pass B holds.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ComposeFramePlan {
    pub(super) indirect: ComposePassPlan,
    pub(super) static_direct: ComposePassPlan,
    pub(super) animated_direct: ComposePassPlan,
}

impl ComposeFramePlan {
    fn new() -> Self {
        Self {
            indirect: ComposePassPlan::empty(ComposePass::Indirect),
            static_direct: ComposePassPlan::empty(ComposePass::StaticDirect),
            animated_direct: ComposePassPlan::empty(ComposePass::AnimatedDirect),
        }
    }

    fn clear(&mut self) {
        self.indirect.reset(ComposePass::Indirect, 0, false);
        self.static_direct
            .reset(ComposePass::StaticDirect, 0, false);
        self.animated_direct
            .reset(ComposePass::AnimatedDirect, 0, false);
    }

    #[cfg(test)]
    pub(super) fn capacities(&self) -> [usize; 3] {
        self.ordered().map(|plan| plan.rows.capacity())
    }

    #[cfg(test)]
    pub(super) fn ordered(&self) -> [&ComposePassPlan; 3] {
        [&self.indirect, &self.static_direct, &self.animated_direct]
    }
}

impl Default for ComposeFramePlan {
    fn default() -> Self {
        Self::new()
    }
}

/// Persistent planner state. Observing a frame may make rows stale; only
/// `commit_pass` makes planned rows current or consumes pending residency work.
/// Per-frame cost scales with gated, pending, and membership-changed rows and
/// those a moved light or mover names; only a control-change repair and forced
/// full-resident compose visit every row.
pub(super) struct StreamedComposePlanner {
    indirect: PassStaleness,
    static_direct: PassStaleness,
    animated_direct: PassStaleness,
    indirect_was_active: bool,
    animated_direct_was_active: bool,
    static_weights: WeightSnapshot,
    animated_weights: WeightSnapshot,
    controls: Option<ComposeControlSnapshot>,
}

impl StreamedComposePlanner {
    /// `rows` bounds every affinity row id the level can name.
    pub(super) fn with_row_capacity(rows: usize) -> Self {
        Self {
            indirect: PassStaleness::with_row_capacity(rows),
            static_direct: PassStaleness::with_row_capacity(rows),
            animated_direct: PassStaleness::with_row_capacity(rows),
            indirect_was_active: false,
            animated_direct_was_active: false,
            static_weights: WeightSnapshot::default(),
            animated_weights: WeightSnapshot::default(),
            controls: None,
        }
    }

    /// Forget trigger history, staleness, and pending work. Observed
    /// membership survives; `clear_membership` drops it with the residency
    /// mirrors.
    #[cfg(test)]
    pub(super) fn reset_generation(&mut self) {
        self.indirect.reset_generation();
        self.static_direct.reset_generation();
        self.animated_direct.reset_generation();
        self.indirect_was_active = false;
        self.animated_direct_was_active = false;
        self.static_weights = WeightSnapshot::default();
        self.animated_weights = WeightSnapshot::default();
        self.controls = None;
    }

    #[cfg(test)]
    pub(super) fn clear_membership(&mut self) {
        self.indirect.clear_membership();
        self.static_direct.clear_membership();
        self.animated_direct.clear_membership();
    }

    pub(super) fn mark_residency_rows(
        &mut self,
        pass: ComposePass,
        rows: impl IntoIterator<Item = u32>,
    ) {
        let staleness = self.pass_mut(pass);
        for row in rows {
            staleness.mark_pending(row);
        }
    }

    #[cfg(test)]
    pub(super) fn plan_frame(&mut self, frame: ComposePlannerFrame<'_>) -> ComposeFramePlan {
        let mut plan = ComposeFramePlan::default();
        self.plan_frame_into(frame, &mut plan);
        plan
    }

    pub(super) fn plan_frame_into(
        &mut self,
        frame: ComposePlannerFrame<'_>,
        plan: &mut ComposeFramePlan,
    ) {
        plan.clear();
        for &(row, membership) in frame.membership_changes {
            self.indirect.observe_membership(row, membership.indirect);
            self.static_direct
                .observe_membership(row, membership.static_direct);
            self.animated_direct
                .observe_membership(row, membership.animated_direct);
        }
        self.indirect.retain_resident_pending();
        self.static_direct.retain_resident_pending();
        self.animated_direct.retain_resident_pending();

        let controls_changed = self
            .controls
            .replace(frame.controls)
            .is_some_and(|previous| previous != frame.controls);
        let indirect_changed = frame.indirect_active || self.indirect_was_active;
        let animated_changed = frame.animated_direct_active || self.animated_direct_was_active;

        if controls_changed {
            self.indirect.full_repair_pending = true;
            self.static_direct.full_repair_pending = true;
            self.animated_direct.full_repair_pending = true;
        }
        // A control change or the exactness switch stales every resident row;
        // otherwise a running curve stales the rows contributing to its pass.
        let resident = controls_changed || frame.force_full_resident;
        let per_source = !controls_changed;
        self.indirect.fire(PassTriggers {
            resident,
            contributing: per_source && indirect_changed,
        });
        self.static_direct.fire(PassTriggers {
            resident,
            contributing: false,
        });
        self.animated_direct.fire(PassTriggers {
            resident,
            contributing: per_source && animated_changed,
        });

        self.indirect_was_active = frame.indirect_active;
        self.animated_direct_was_active = frame.animated_direct_active;

        self.observe_weights(
            frame.light_rows,
            frame.effective_static_weights,
            frame.effective_animated_weights,
        );

        // A travelling mover stales only rows carrying its entries, in only
        // the passes those entries feed: static lights Pass A (and Pass B
        // through Pass A's planned rows below), animated-baked lights Pass B,
        // its bounce entries the indirect pass. Staleness persists to the
        // next commit, so a change on a frame that records no compose is
        // never lost. No light's state stales a row here.
        for &slot in frame.mover_changes {
            for &row in frame.mover_rows.bounce_by_mover.rows(slot) {
                self.indirect.mark_stale(row);
            }
            for &row in frame.mover_rows.static_by_mover.rows(slot) {
                self.static_direct.mark_stale(row);
            }
            for &row in frame.mover_rows.animated_by_mover.rows(slot) {
                self.animated_direct.mark_stale(row);
            }
        }

        if !frame.records_compose {
            return;
        }

        let scope = PlanScope {
            gated: frame.gated_rows,
            force_full_resident: frame.force_full_resident,
            deferred: frame.deferred,
            pending_only: frame.pending_only,
        };
        self.indirect
            .plan_into(ComposePass::Indirect, scope, &mut plan.indirect);
        self.static_direct
            .plan_into(ComposePass::StaticDirect, scope, &mut plan.static_direct);
        // Planning Pass A creates durable Pass-B retry work before encoding.
        // Membership is already observed, so a row Pass B does not hold (a
        // level without id-45) would only be dropped as non-resident later.
        for &row in &plan.static_direct.rows {
            if self.animated_direct.resident(row) {
                self.animated_direct.mark_pending(row);
            }
        }
        self.animated_direct.plan_into(
            ComposePass::AnimatedDirect,
            scope,
            &mut plan.animated_direct,
        );
    }

    /// A light whose promotion weight moved stales only the direct rows its
    /// term reaches: a static light's in Pass A (and in Pass B through Pass A's
    /// planned rows), an animated-baked light's in Pass B. Bounce holds no
    /// promotion, so no weight stales an indirect row. Weights seen already
    /// stale nothing again.
    pub(super) fn observe_weights(
        &mut self,
        light_rows: &DirectLightRows,
        static_weights: &[f32],
        animated_weights: &[f32],
    ) {
        self.static_weights.observe(static_weights, |light| {
            for &row in light_rows.static_direct.rows(light) {
                self.static_direct.mark_reweighed(row);
            }
        });
        self.animated_weights.observe(animated_weights, |light| {
            for &row in light_rows.animated_direct.rows(light) {
                self.animated_direct.mark_reweighed(row);
            }
        });
    }

    /// Whether `weights` are the static lights' own as last observed.
    #[cfg(test)]
    pub(super) fn last_saw_static(&self, weights: &[f32]) -> bool {
        self.static_weights.last_saw(weights)
    }

    /// Take the rows that composed off the lists [`Self::take_reweighed_rows`]
    /// walks, before the next weights are seen: one they stale again then goes
    /// behind those that have waited longer. Weights that move every frame
    /// would else keep a held set at its first rows.
    pub(super) fn settle_reweighed_rows(&mut self) {
        self.static_direct.retain_reweighed();
        self.animated_direct.retain_reweighed();
    }

    /// Plan the rows stale by a light's weight while `room` lasts, for a set no
    /// frame samples. A row in `deferred` waits for its first compose, which
    /// takes the weight with it.
    pub(super) fn take_reweighed_rows(
        &mut self,
        deferred: Option<&RowBitSet>,
        room: &mut RowPassRoom,
    ) {
        let waits = |row: u32| deferred.is_some_and(|rows| rows.contains(&row));
        for at in 0..self.static_direct.reweighed_len() {
            let row = self.static_direct.reweighed_at(at);
            if self.static_direct.is_pending(row) || waits(row) {
                continue;
            }
            if !room.take(self.static_row_passes(row)) {
                return;
            }
            self.static_direct.mark_pending(row);
        }
        for at in 0..self.animated_direct.reweighed_len() {
            let row = self.animated_direct.reweighed_at(at);
            // A row Pass A takes this frame goes through Pass B with it.
            if self.animated_direct.is_pending(row)
                || self.static_direct.is_pending(row)
                || waits(row)
            {
                continue;
            }
            if !room.take(1) {
                return;
            }
            self.animated_direct.mark_pending(row);
        }
    }

    /// Whether the rows stale by a light's weight compose in `row_passes`.
    /// Looks at no more of them than that.
    pub(super) fn reweighed_rows_fit(&self, row_passes: usize) -> bool {
        let fixed = self.static_direct.reweighed_rows();
        let fixed = fixed.map(|row| self.static_row_passes(row));
        let animated = self.animated_direct.reweighed_rows();
        let animated = animated.filter(|&row| !self.static_direct.is_reweighed(row));
        let mut left = row_passes;
        fixed.chain(animated.map(|_| 1)).all(|cost| {
            let fits = cost <= left;
            left = left.saturating_sub(cost);
            fits
        })
    }

    /// Pass A's rewrite of a row, and Pass B's after it.
    fn static_row_passes(&self, row: u32) -> usize {
        1 + usize::from(self.animated_direct.resident(row))
    }

    pub(super) fn commit_pass(&mut self, plan: &ComposePassPlan) {
        self.pass_mut(plan.pass).commit(plan);
    }

    /// `row` holds planned work some pass has yet to commit.
    pub(super) fn is_pending(&self, row: u32) -> bool {
        [&self.indirect, &self.static_direct, &self.animated_direct]
            .iter()
            .any(|pass| pass.is_pending(row))
    }

    /// Every pass's planned rows that have yet to commit, a row once a pass.
    pub(super) fn pending_rows(&self) -> impl Iterator<Item = u32> + '_ {
        [&self.indirect, &self.static_direct, &self.animated_direct]
            .into_iter()
            .flat_map(PassStaleness::pending_rows)
    }

    /// Resident rows still lagging for `pass`. O(1).
    pub(super) fn lagging_rows(&self, pass: ComposePass) -> usize {
        self.pass(pass).lagging_count()
    }

    fn pass(&self, pass: ComposePass) -> &PassStaleness {
        match pass {
            ComposePass::Indirect => &self.indirect,
            ComposePass::StaticDirect => &self.static_direct,
            ComposePass::AnimatedDirect => &self.animated_direct,
        }
    }

    fn pass_mut(&mut self, pass: ComposePass) -> &mut PassStaleness {
        match pass {
            ComposePass::Indirect => &mut self.indirect,
            ComposePass::StaticDirect => &mut self.static_direct,
            ComposePass::AnimatedDirect => &mut self.animated_direct,
        }
    }

    #[cfg(test)]
    pub(super) fn is_stale(&self, pass: ComposePass, row: u32) -> bool {
        self.pass(pass).is_stale(row)
    }

    #[cfg(test)]
    pub(super) fn is_resident(&self, pass: ComposePass, row: u32) -> bool {
        self.pass(pass).resident(row)
    }

    #[cfg(test)]
    pub(super) fn observed_membership(&self, pass: ComposePass, row: u32) -> PassMembership {
        self.pass(pass).observed_membership(row)
    }

    #[cfg(test)]
    pub(super) fn reset_visited_for_test(&mut self) {
        self.indirect.visited = 0;
        self.static_direct.visited = 0;
        self.animated_direct.visited = 0;
    }

    #[cfg(test)]
    pub(super) fn visited_for_test(&self) -> usize {
        self.indirect.visited + self.static_direct.visited + self.animated_direct.visited
    }

    #[cfg(test)]
    pub(super) fn set_generation_for_test(&mut self, pass: ComposePass, generation: u64) {
        self.pass_mut(pass).set_generation_for_test(generation);
    }
}
