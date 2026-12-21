//! Probe planning's frame-thread time budget: its steps, its counted
//! ceilings and its time, drawn from the probes' CPU share.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Reflection-probe residency)

use std::time::Duration;

use postretro_level_format::reflection_probes::{WATER_PROBE_CEILING, WORLD_PROBE_CEILING};
use postretro_render_cpu::frame_budget::{BudgetClock, BudgetLimits, FrameBudget};
use postretro_render_cpu::streaming_gpu_limits::streaming_gpu_limits;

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
/// reads, short of the step's drain-wide ceiling: each class plans at least
/// one departure and one install a drain when it has them and the ceiling
/// has room.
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

/// Installs one drain plans at most: the permit count, or the probe batch's
/// GPU-sized count where that is lower.
const PROBE_INSTALLS_PER_DRAIN: usize = {
    let gpu = streaming_gpu_limits().probe_installs_per_drain;
    if gpu < MAX_PROBE_STREAM_PERMITS {
        gpu
    } else {
        MAX_PROBE_STREAM_PERMITS
    }
};

impl ProbePlanStep {
    /// The playback row's order.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub(crate) const ALL: [Self; PROBE_PLAN_STEPS] = [Self::Departures, Self::Installs];

    pub(crate) const fn index(self) -> usize {
        match self {
            Self::Departures => 0,
            Self::Installs => 1,
        }
    }

    /// The playback row's label.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Departures => "departures",
            Self::Installs => "installs",
        }
    }

    /// Each step's counted ceiling over a drain, both classes together:
    /// structural, never a machine's speed. Departures are planned probes,
    /// which the two classes' slot ceilings bound; installs are ready
    /// records, which the permit count bounds, and the drain's one probe
    /// batch, whose GPU work the probe installs a drain bound
    /// ([`StreamingGpuLimits`](postretro_render_cpu::streaming_gpu_limits::StreamingGpuLimits)),
    /// a count today equal to the permits.
    pub(crate) const CEILINGS: [u64; PROBE_PLAN_STEPS] = [
        (WATER_PROBE_CEILING + WORLD_PROBE_CEILING) as u64,
        PROBE_INSTALLS_PER_DRAIN as u64,
    ];
}

/// A session's plans so far, as the playback row reads them: the budgeted
/// steps' frame-thread nanoseconds (both classes' passes, with the commit of
/// what they reached; the rest of `probe_drain` lies outside), the ready
/// probes the budget cut, each time it cut one, and per step the drains a
/// ceiling stopped it in with work left before the clock.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ProbePlanCounters {
    pub(crate) steps_ns: u64,
    pub(crate) cut: u64,
    pub(crate) ceiling_stops: [u64; PROBE_PLAN_STEPS],
}

impl ProbePlanCounters {
    /// The plans after `before`: each count's difference.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub(crate) fn since(self, before: Self) -> Self {
        Self {
            steps_ns: self.steps_ns.saturating_sub(before.steps_ns),
            cut: self.cut.saturating_sub(before.cut),
            ceiling_stops: std::array::from_fn(|step| {
                self.ceiling_stops[step].saturating_sub(before.ceiling_stops[step])
            }),
        }
    }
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
