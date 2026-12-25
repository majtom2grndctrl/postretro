// What a drain's bounded steps took, the time budget they share, and which of them a count stopped with work left.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds), §12 (Camera-Route Playback)

use std::time::{Duration, Instant};

use postretro_level_loader::{DrainBounds, LightmapLeft};

use crate::frame_budget::{BudgetLimits, FrameBudget};

use super::LightmapPoolModel;
use super::reset_spread::RESET_CLEARS_PER_DRAIN;

/// The frame-thread steps whose work a drain bounds, or that spend the time
/// those steps share, as the playback record reports them. The rest of a
/// drain is its fixed work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrainStep {
    /// Pairs that waited out a level hold, seated whole: never cut.
    Waiters,
    /// The drain's other pairs: cut pairs, newly admitted mandatory and
    /// visible pairs, and band pairs, with a failed first try's pool checks
    /// and a jam's growth pass.
    Placement,
    /// Room held for changed targets, and retries of those without room.
    RoomHolding,
    /// A from-empty reset's old table entries, cleared.
    ResetClearing,
}

impl DrainStep {
    pub const COUNT: usize = 4;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Waiters,
        Self::Placement,
        Self::RoomHolding,
        Self::ResetClearing,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Waiters => "waiters",
            Self::Placement => "placement",
            Self::RoomHolding => "room_holding",
            Self::ResetClearing => "reset_clearing",
        }
    }
}

/// The time budget's own steps, finer than the reported ones: each takes at
/// least one unit a pass whatever the clock reads, so a spent clock still
/// moves every list a unit a drain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightmapBudgetStep {
    /// A hold's mandatory and visible waiters, each seated alone: exempt.
    Waiters,
    /// Pairs the budget cut in an earlier drain, oldest cut first.
    CutPairs,
    /// Newly admitted mandatory and visible pairs, and a failed first try's
    /// pool checks and a jam's growth pass, each a pass of its own.
    NewPairs,
    /// One roomless candidate tried, a pass per pool.
    RoomHolding,
    /// Band pairs, a band waiter among them exempt.
    Band,
    /// One old table entry cleared.
    Clearing,
}

/// The budget's steps.
pub const LIGHTMAP_BUDGET_STEPS: usize = 6;

/// A lightmap drain's budget limits, by [`LightmapBudgetStep`].
pub type LightmapBudgetLimits = BudgetLimits<LIGHTMAP_BUDGET_STEPS>;

impl LightmapBudgetStep {
    pub const ALL: [Self; LIGHTMAP_BUDGET_STEPS] = [
        Self::Waiters,
        Self::CutPairs,
        Self::NewPairs,
        Self::RoomHolding,
        Self::Band,
        Self::Clearing,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Waiters => "waiters",
            Self::CutPairs => "cut_pairs",
            Self::NewPairs => "new_pairs",
            Self::RoomHolding => "room_holding",
            Self::Band => "band",
            Self::Clearing => "clearing",
        }
    }

    /// The reported step it counts in.
    pub const fn reported(self) -> DrainStep {
        match self {
            Self::Waiters => DrainStep::Waiters,
            Self::CutPairs | Self::NewPairs | Self::Band => DrainStep::Placement,
            Self::RoomHolding => DrainStep::RoomHolding,
            Self::Clearing => DrainStep::ResetClearing,
        }
    }

    /// Each step's counted ceiling. Clearing's is structural: what one
    /// warmed staging buffer holds in table entries. The others are
    /// `u64::MAX`, their inputs bounding them: the batch's pairs, which the
    /// permit cap bounds, and the targets the model holds.
    pub const CEILINGS: [u64; LIGHTMAP_BUDGET_STEPS] = [
        u64::MAX,
        u64::MAX,
        u64::MAX,
        u64::MAX,
        u64::MAX,
        RESET_CLEARS_PER_DRAIN as u64,
    ];
}

/// Where room holding runs in a drain: the owner's order places pairs first;
/// today's held room before the first try. Either way, while a reset's old
/// entries remain, clearing runs before the waiters and pairs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StepOrder {
    /// Waiters, cut pairs, other mandatory and visible pairs, room holding,
    /// band pairs, clearing.
    #[default]
    PairsFirst,
    /// Waiters, room holding, cut pairs and the first try, band pairs,
    /// clearing: the order before the time budget.
    RoomFirst,
}

/// One drain's steps, read after it planned; a held drain runs none but
/// clearing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DrainSteps {
    /// Frame-thread nanoseconds, by [`DrainStep`]. Always timed: two clock
    /// reads a step that runs.
    pub ns: [u64; DrainStep::COUNT],
    /// Units each step took, by [`DrainStep`]: pairs tried or seated,
    /// candidates tried, entries cleared.
    pub units: [u64; DrainStep::COUNT],
    /// Units by [`LightmapBudgetStep`], for a per-unit price.
    pub budget_units: [u64; LIGHTMAP_BUDGET_STEPS],
    /// A count stopped the step with work left for a later drain, before the
    /// clock did.
    pub at_ceiling: [bool; DrainStep::COUNT],
    /// The drain ran with no time budget and no ceiling.
    pub lifted: bool,
    /// Target units the drain applied: every one its batch carried, reset
    /// targets, sets and removes. Their application is fixed work, outside
    /// the time budget.
    pub target_units: u64,
    /// Nanoseconds applying them took on the drain's apply clock, which the
    /// outcome reports and the controller sizes its slices from: the wall
    /// clock, or a harness's fixed price a unit (`price_target_units`, in
    /// test builds). 0 when it applied none.
    pub target_apply_ns: u64,
    /// The same application on the wall clock, whatever the apply clock: a
    /// harness's measurement of the cost a unit.
    pub target_apply_wall_ns: u64,
}

impl LightmapPoolModel {
    /// The last drain's steps.
    pub fn drain_steps(&self) -> DrainSteps {
        self.steps
    }

    /// Plan every play drain on `limits` from now on: the renderer's and the
    /// harnesses' choice. A model that never asks plans every drain lifted,
    /// as the level compiler's dry run does; a Settling drain is lifted
    /// whatever.
    pub fn budget_drains(&mut self, limits: LightmapBudgetLimits) {
        self.budget_limits = Some(limits);
    }

    /// Plan without a time budget from now on.
    pub fn lift_drain_budget(&mut self) {
        self.budget_limits = None;
    }

    /// Whether play drains run on a time budget.
    pub fn budgets_drains(&self) -> bool {
        self.budget_limits.is_some()
    }

    /// Where room holding runs from now on.
    pub fn set_step_order(&mut self, order: StepOrder) {
        self.step_order = order;
    }

    pub fn step_order(&self) -> StepOrder {
        self.step_order
    }

    /// Start the drain's budget: at its first budgeted step, so the work
    /// before it stays the drain's fixed work.
    pub(super) fn open_budget(&mut self, bounds: DrainBounds<LightmapLeft>) {
        self.budget = match (&self.budget_limits, bounds) {
            (Some(limits), DrainBounds::Play) => FrameBudget::open(limits),
            (Some(limits), DrainBounds::Left(left)) => FrameBudget::open_leftover(&BudgetLimits {
                time: left.time.min(limits.time),
                ..limits.clone()
            }),
            (None, _) | (_, DrainBounds::Lifted) => FrameBudget::lifted(),
        };
        self.budget_open = true;
    }

    /// The last drain's time in the steps its time budget covers. The rest
    /// of the drain is its fixed work.
    pub fn budgeted_time(&self) -> Duration {
        Duration::from_nanos(self.steps.ns.iter().sum())
    }

    /// The drain's budget, opened on first use: a held drain's clearing.
    pub(super) fn budget(&mut self) -> &mut FrameBudget<LIGHTMAP_BUDGET_STEPS> {
        if !self.budget_open {
            self.open_budget(self.left.map_or(DrainBounds::Play, DrainBounds::Left));
        }
        &mut self.budget
    }

    /// Whether `step` may take another unit.
    pub(super) fn may_continue(&mut self, step: LightmapBudgetStep) -> bool {
        self.budget().may_continue(step as usize)
    }

    /// [`Self::may_continue`] for a step of cheap units.
    pub(super) fn may_continue_cheap(&mut self, step: LightmapBudgetStep) -> bool {
        self.budget().may_continue_cheap(step as usize)
    }

    /// `step` took a unit the budget allowed.
    pub(super) fn take_unit(&mut self, step: LightmapBudgetStep) {
        self.budget().record(step as usize);
    }

    /// `step` took a unit the budget never refuses.
    pub(super) fn take_exempt_unit(&mut self, step: LightmapBudgetStep) {
        self.budget().record_exempt(step as usize);
    }

    /// A later pass of `step`: its first unit goes whatever the clock reads.
    pub(super) fn begin_pass(&mut self, step: LightmapBudgetStep) {
        self.budget().begin_pass(step as usize);
    }

    /// Copy the budget's units and ceiling stops into the drain's steps.
    pub(super) fn close_budget(&mut self) {
        let budget = &self.budget;
        let units = budget.units();
        let at_ceiling = budget.at_ceiling();
        self.steps.budget_units = units;
        self.steps.lifted = budget.is_lifted();
        for step in LightmapBudgetStep::ALL {
            let reported = step.reported() as usize;
            self.steps.units[reported] += units[step as usize];
            self.steps.at_ceiling[reported] |= at_ceiling[step as usize];
        }
        self.budget_open = false;
    }

    /// Price every applied target unit at `ns` from now on, in place of the
    /// wall clock, so a harness's slice sizes repeat exactly; `None`
    /// restores the wall clock.
    #[cfg(any(test, feature = "test-support"))]
    pub fn price_target_units(&mut self, ns: Option<u64>) {
        self.target_unit_price = ns;
    }

    /// Apply the request's target units, timed: their count and time go in
    /// the drain's steps. Work outside the time budget, whatever its clock.
    pub(super) fn apply_targets_timed(&mut self, request: super::DrainRequest<'_>) {
        let units = request.target_units() as u64;
        if units == 0 {
            // Nothing to apply but a reset of no targets: its untargeting
            // stays the drain's fixed work, unpriced.
            self.apply_targets(request);
            return;
        }
        let started = Instant::now();
        self.apply_targets(request);
        let wall = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.steps.target_units = units;
        self.steps.target_apply_wall_ns = wall;
        self.steps.target_apply_ns = self.applied_unit_ns(units, wall);
    }

    #[cfg(any(test, feature = "test-support"))]
    fn applied_unit_ns(&self, units: u64, wall: u64) -> u64 {
        self.target_unit_price
            .map_or(wall, |price| price.saturating_mul(units))
    }

    #[cfg(not(any(test, feature = "test-support")))]
    fn applied_unit_ns(&self, _units: u64, wall: u64) -> u64 {
        wall
    }

    /// Run `work` as part of `step`.
    pub(super) fn timed(&mut self, step: DrainStep, work: impl FnOnce(&mut Self)) {
        let started = Instant::now();
        work(self);
        let ns = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
        let total = &mut self.steps.ns[step as usize];
        *total = total.saturating_add(ns);
    }
}
