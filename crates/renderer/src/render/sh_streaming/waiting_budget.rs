//! The SH drain's waiting budget: while a mandatory cluster waits on the
//! stream past the controller's trigger, each play drain's time budget steps
//! up toward a cap, within what the frame's earlier streaming drains left of
//! their one CPU ceiling, and its counted ceilings and landing bound scale with
//! it; once none waits past the trigger, it steps back to base. Also the
//! always-on clock that measures SH's fixed work, the drain's time outside
//! its budgeted steps.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Bounded SH pool)

use std::time::{Duration, Instant};

use super::drain_limits::{DrainCeilings, DrainLimits};
use super::*;
use crate::render::uploads::SliceBound;
use crate::render::uploads::stream_landing::{LandedSlices, LandingBound};
use postretro_level_loader::{DrainBounds, ShLeft};
use postretro_render_cpu::streaming_ledger::{DrainSpend, STREAMING_DRAINS_CPU_CEILING};

/// How far one drain's budget rises above the previous drain's while a
/// mandatory cluster waits past the trigger, and falls back once none does:
/// 0.8 ms, so the cap is three steps above the 0.6 ms base (1.4, 2.2, 3.0
/// ms). On a Mac replay a 0.4 ms step took six drains to reach the cap
/// while the longest mandatory waits ran 15–59 drains; at that replay's 1.0
/// ms per placed MiB, the first raised drain places about 1.4 MiB.
/// Provisional: a GTX 1660 Super replay may move it.
pub(super) const SH_WAIT_BUDGET_STEP: Duration = Duration::from_micros(800);

/// The most a raised budget reaches: five times the base, leaving 1 ms of the
/// drains' 4 ms to SH's fixed work and the drains before it. A Mac replay
/// placed about 1.0 ms per MiB once placement worked per run, so the cap
/// places about 3 MiB a drain. Provisional: kept after that replay; a GTX
/// 1660 Super replay may move it.
pub(super) const SH_WAIT_BUDGET_CAP: Duration = Duration::from_millis(3);

/// The most a raised landing bound reaches, its own GPU cap: on the GTX 1660
/// Super a 4 MiB / 2,048-copy slice cost 1.4–1.9 ms of GPU, against the
/// base bound's 0.35–0.48 ms. Provisional: kept after a Mac replay; a 1660
/// replay may move it.
pub(super) const SH_LANDING_GPU_CAP: SliceBound = SliceBound {
    bytes: 4 * 1024 * 1024,
    copies: 2_048,
};

/// How the waiting budget moves. Tests set their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct WaitingBudgetConfig {
    pub(super) step: Duration,
    pub(super) cap: Duration,
    pub(super) landing_cap: SliceBound,
    /// The streaming drains' one ceiling.
    pub(super) shared: Duration,
}

impl WaitingBudgetConfig {
    pub(super) const PLAY: Self = Self {
        step: SH_WAIT_BUDGET_STEP,
        cap: SH_WAIT_BUDGET_CAP,
        landing_cap: SH_LANDING_GPU_CAP,
        shared: STREAMING_DRAINS_CPU_CEILING,
    };
}

/// What a drain reads to set its budget.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct WaitingInputs {
    /// The controller's flag: a mandatory cluster waits past the trigger.
    pub(super) waiting: bool,
    /// The frame-thread time of the streaming drains that ran before the SH
    /// drain this frame, probe planning included (`render/streaming_spend.rs`).
    pub(super) earlier_spend: Duration,
    /// SH's fixed work in the previous drain ([`FixedWorkClock`]).
    pub(super) fixed_work: Duration,
}

/// The budget level a level's play drains carry from one to the next.
///
/// Each play drain's budget is the previous play drain's plus one step while
/// a mandatory cluster waits past the trigger, up to the cap, else minus one
/// step, down to base; then at most what the frame's earlier streaming
/// drains left of the one ceiling, after SH's fixed work in the previous drain,
/// and never below base. Base is what quiet play runs at, and the shares
/// already fit it, so the leftover clamps only the raise. A clamped drain is
/// the next drain's previous, so a raise climbs again from it.
///
/// The first play drain of a level, and the first after a Settling drain or
/// any other unlimited drain, steps from base: one step above it when the
/// trigger holds, base when not. Its leftover counts the previous drain's
/// fixed work whatever that drain was.
#[derive(Debug, Clone)]
pub(super) struct WaitingBudget {
    pub(super) config: WaitingBudgetConfig,
    /// The previous play drain's budget; `None` before the first play drain
    /// and after an unlimited one.
    previous: Option<Duration>,
}

impl Default for WaitingBudget {
    fn default() -> Self {
        Self::with_config(WaitingBudgetConfig::PLAY)
    }
}

impl WaitingBudget {
    pub(super) fn with_config(config: WaitingBudgetConfig) -> Self {
        Self {
            config,
            previous: None,
        }
    }

    /// The budget in force for a play drain whose base budget is `base`.
    pub(super) fn play_drain(&mut self, base: Duration, inputs: WaitingInputs) -> Duration {
        let config = &self.config;
        let previous = self.previous.unwrap_or(base);
        let stepped = if inputs.waiting {
            previous
                .saturating_add(config.step)
                .min(config.cap.max(base))
        } else {
            previous.saturating_sub(config.step).max(base)
        };
        let leftover = config
            .shared
            .saturating_sub(inputs.earlier_spend)
            .saturating_sub(inputs.fixed_work);
        let time = stepped.min(leftover).max(base);
        self.previous = Some(time);
        time
    }

    /// A Settling drain or capture's synchronous path ran unlimited: the next
    /// play drain steps from base.
    pub(super) fn unlimited_drain(&mut self) {
        self.previous = None;
    }
}

/// `value` × `time` / `base`, rounded down, saturating; `u64::MAX` (no
/// ceiling) stays so.
fn scale(value: u64, base: Duration, time: Duration) -> u64 {
    if value == u64::MAX || base.is_zero() {
        return value;
    }
    let scaled = u128::from(value) * time.as_nanos() / base.as_nanos();
    u64::try_from(scaled).unwrap_or(u64::MAX)
}

/// Every counted ceiling scaled in proportion to the budget in force.
pub(super) fn scaled_ceilings(
    ceilings: DrainCeilings,
    base: Duration,
    time: Duration,
) -> DrainCeilings {
    let s = |value| scale(value, base, time);
    DrainCeilings {
        evict_walked: s(ceilings.evict_walked),
        evict_released_words: s(ceilings.evict_released_words),
        evict_cleared_rows: s(ceilings.evict_cleared_rows),
        evict_requested_writes: s(ceilings.evict_requested_writes),
        place_nodes: s(ceilings.place_nodes),
        place_patches: s(ceilings.place_patches),
        place_rows: s(ceilings.place_rows),
        promote_words: s(ceilings.promote_words),
        clear_words: s(ceilings.clear_words),
        clear_rows: s(ceilings.clear_rows),
    }
}

/// The landing bound scaled in proportion to the budget in force, up to
/// `cap` and never below `bound`.
pub(super) fn scaled_landing(
    bound: SliceBound,
    cap: SliceBound,
    base: Duration,
    time: Duration,
) -> SliceBound {
    let copies = scale(u64::from(bound.copies), base, time)
        .min(u64::from(cap.copies))
        .max(u64::from(bound.copies));
    SliceBound {
        bytes: scale(bound.bytes, base, time)
            .min(cap.bytes)
            .max(bound.bytes),
        copies: u32::try_from(copies).unwrap_or(u32::MAX),
    }
}

/// What one drain ran under, for the playback row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShBudgetInForce {
    /// The time budget promotion, eviction and placement shared.
    pub time_ns: u64,
    /// Above the base budget.
    pub raised: bool,
    /// The landing bound's staged bytes.
    pub landing_bytes: u64,
}

/// SH's fixed work in a drain: its frame-thread time outside the budgeted
/// steps (promotion, eviction and placement), the mover flush included.
/// Always on, unlike the phase split: two clock reads a drain, and two a
/// budgeted segment, a few a cluster.
#[derive(Debug, Default)]
pub(in crate::render) struct FixedWorkClock {
    opened: Option<Instant>,
    /// When the running budgeted segment began.
    budgeted_since: Option<Instant>,
    budgeted: Duration,
    /// The closed drain's fixed work, where a reopening goes on from.
    carried: Duration,
    last_fixed: Duration,
}

impl FixedWorkClock {
    pub(super) fn open(&mut self, now: Instant) {
        self.opened = Some(now);
        self.budgeted_since = None;
        self.budgeted = Duration::ZERO;
        self.carried = Duration::ZERO;
    }

    /// Count the time from `now` into the last closed drain's fixed work.
    pub(super) fn reopen(&mut self, now: Instant) {
        self.open(now);
        self.carried = self.last_fixed;
    }

    /// The running phase changed: `budgeted` is whether the new one is.
    /// `now` is read only when that changes what runs.
    pub(super) fn switch(&mut self, budgeted: bool, now: impl FnOnce() -> Instant) {
        if self.opened.is_none() || budgeted == self.budgeted_since.is_some() {
            return;
        }
        let now = now();
        match self.budgeted_since.take() {
            Some(since) => self.budgeted += now.saturating_duration_since(since),
            None => self.budgeted_since = Some(now),
        }
    }

    pub(super) fn close(&mut self, now: Instant) {
        let Some(opened) = self.opened.take() else {
            return;
        };
        if let Some(since) = self.budgeted_since.take() {
            self.budgeted += now.saturating_duration_since(since);
        }
        self.last_fixed = now
            .saturating_duration_since(opened)
            .saturating_sub(self.budgeted)
            .saturating_add(self.carried);
    }

    /// The last closed drain's fixed work; zero before the first.
    pub(super) fn last_fixed(&self) -> Duration {
        self.last_fixed
    }

    /// The drain just closed: its whole time, and its budgeted steps'.
    pub(super) fn last_spend(&self) -> DrainSpend {
        DrainSpend {
            total: self.last_fixed.saturating_add(self.budgeted),
            budgeted: self.budgeted,
        }
    }

    /// A closed clock whose last drain's fixed work was `fixed` (tests
    /// script it).
    #[cfg(test)]
    pub(super) fn scripted(fixed: Duration) -> Self {
        Self {
            last_fixed: fixed,
            ..Self::default()
        }
    }
}

impl ShResidencyState {
    /// What this drain runs under: its limits and its landing bound. `None`
    /// for a lifted drain and capture's synchronous path, which run
    /// unlimited and leave the next play drain to step from base. A play
    /// drain's time budget follows the waiting budget, and its counted
    /// ceilings and landing bound scale with it. A drain beside the running
    /// level's never raises: it gets the time and the landing bound's rest
    /// that level left, under the base ceilings, and leaves the waiting
    /// budget at base. Takes the earlier drains' time, so a frame where none
    /// ran reads none.
    pub(super) fn budget_in_force(
        &mut self,
        batch: &ShDrainBatch,
    ) -> Option<(DrainLimits, LandingBound)> {
        let earlier_spend = std::mem::take(&mut self.earlier_spend);
        if batch.bounds.lifted() || self.limits_off {
            self.waiting_budget.unlimited_drain();
            self.meter.set_budget(None);
            return None;
        }
        let base_landing = self.landing_bound();
        if let DrainBounds::Left(left) = batch.bounds {
            return Some(self.leftover_in_force(left, base_landing));
        }
        // No time budget (tests that limit by count alone): nothing scales.
        let Some(base) = self.limits.time else {
            self.meter.set_budget(None);
            return Some((self.limits.clone(), base_landing.into()));
        };
        let inputs = WaitingInputs {
            waiting: batch.mandatory_wait_past_trigger,
            earlier_spend,
            fixed_work: self.meter.fixed.last_fixed(),
        };
        let time = self.waiting_budget.play_drain(base, inputs);
        let landing = scaled_landing(
            base_landing,
            self.waiting_budget.config.landing_cap,
            base,
            time,
        );
        self.meter.set_budget(Some(ShBudgetInForce {
            time_ns: u64::try_from(time.as_nanos()).unwrap_or(u64::MAX),
            raised: time > base,
            landing_bytes: landing.bytes,
        }));
        let limits = DrainLimits {
            ceilings: scaled_ceilings(self.limits.ceilings, base, time),
            time: Some(time),
            clock: self.limits.clock.clone(),
        };
        Some((limits, landing.into()))
    }

    fn leftover_in_force(
        &mut self,
        left: ShLeft,
        bound: SliceBound,
    ) -> (DrainLimits, LandingBound) {
        let time = self
            .limits
            .time
            .map_or(left.time, |base| base.min(left.time));
        self.meter.set_budget(Some(ShBudgetInForce {
            time_ns: u64::try_from(time.as_nanos()).unwrap_or(u64::MAX),
            raised: false,
            landing_bytes: bound.bytes.saturating_sub(left.landed_bytes),
        }));
        let limits = DrainLimits {
            time: Some(time),
            ..self.limits.clone()
        };
        // A size change the running level waits on lands one slice whatever
        // that level landed.
        let landed_any = left.landed_bytes > 0 || left.landed_copies > 0;
        let landed = LandedSlices {
            slices: u64::from(landed_any && !self.growth.is_awaited()),
            bytes: left.landed_bytes,
            copies: left.landed_copies,
        };
        (limits, LandingBound { bound, landed })
    }

    /// The frame-thread time of the streaming drains before this one, for the
    /// next drain.
    pub(in crate::render) fn set_earlier_spend(&mut self, spend: Duration) {
        self.earlier_spend = spend;
    }
}
