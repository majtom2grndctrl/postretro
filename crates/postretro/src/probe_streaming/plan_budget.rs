//! Probe planning's frame-thread time budget: its steps, its counted
//! ceilings and its time, drawn from the probes' CPU share.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Reflection-probe residency)

use std::time::Duration;

use postretro_level_format::reflection_probes::{WATER_PROBE_CEILING, WORLD_PROBE_CEILING};
use postretro_render_cpu::frame_budget::{BudgetClock, BudgetLimits, FrameBudget};

use super::MAX_PROBE_STREAM_PERMITS;

/// The probes' CPU share: the worst probe drain at the largest tile with
/// permits full on the slower measured target, 1.04 ms (Mac, glossy 512
/// teleport, run 3), plus a quarter (plan.md, *Figures for part 2*).
pub(crate) const PROBE_CPU_SHARE: Duration = Duration::from_micros(1_300);

/// The probe drain's worst work outside its budgeted step: the renderer's
/// probe drain, the landing, and the plan's bookkeeping around its steps.
/// Provisional. Checkpoint 2 timed the probe drain whole (`probe_drain`, the
/// plan and the renderer drain together), so this takes that whole worst
/// drain, 1.04 ms (plan.md, *Figures for part 2*), as its upper bound.
/// Checkpoint 3 (Task 14) measures it apart from the plan's steps and sets
/// it from that.
pub(crate) const PROBE_DRAIN_WORK_OUTSIDE_PLAN: Duration = Duration::from_micros(1_040);

/// A play drain's time for the plan's steps: the probes' share less the
/// drain's work outside them, 0.26 ms. A settling drain, and capture's
/// synchronous preload, plan lifted.
pub(crate) const PROBE_PLAN_TIME_BUDGET: Duration =
    PROBE_CPU_SHARE.saturating_sub(PROBE_DRAIN_WORK_OUTSIDE_PLAN);

const _: () = assert!(!PROBE_PLAN_TIME_BUDGET.is_zero());

/// The plan's budgeted steps. Each class runs a pass of each, departures
/// then installs, and every pass takes its first unit whatever the clock
/// reads: each class plans at least one departure and one install a drain
/// when it has them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProbePlanStep {
    /// One planned probe past its hysteresis, evicted.
    Departures,
    /// One ready probe in capacity order: installed, with its capacity
    /// victim when it needs one, or yielded.
    Installs,
}

/// The plan's budgeted steps.
pub(crate) const PROBE_PLAN_STEPS: usize = 2;

pub(crate) type ProbePlanBudget = FrameBudget<PROBE_PLAN_STEPS>;
pub(crate) type ProbePlanLimits = BudgetLimits<PROBE_PLAN_STEPS>;

impl ProbePlanStep {
    pub(crate) const fn index(self) -> usize {
        match self {
            Self::Departures => 0,
            Self::Installs => 1,
        }
    }

    /// Each step's counted ceiling over a drain, both classes together:
    /// structural, never a machine's speed. Departures are planned probes,
    /// which the two classes' slot ceilings bound; installs are ready
    /// records, which the permit count bounds.
    pub(crate) const CEILINGS: [u64; PROBE_PLAN_STEPS] = [
        (WATER_PROBE_CEILING + WORLD_PROBE_CEILING) as u64,
        MAX_PROBE_STREAM_PERMITS as u64,
    ];
}

/// A play drain's plan limits: the wall clock, the time budget and the
/// structural ceilings.
pub(crate) fn probe_plan_limits() -> ProbePlanLimits {
    BudgetLimits {
        time: PROBE_PLAN_TIME_BUDGET,
        clock: BudgetClock::Wall,
        ceilings: ProbePlanStep::CEILINGS,
    }
}
