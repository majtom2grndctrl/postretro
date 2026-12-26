//! One frame's streaming spend, by resource, and what the running level's
//! drains leave of the frame's one set of bounds for a level streaming beside
//! it: whether each of its drains runs, for how long, and how much GPU work.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads)

use std::time::Duration;

use postretro_level_format::lightmap_pool::PerPool;
use postretro_level_loader::{LightmapLeft, ProbeLeft, ShLeft};

use crate::streaming_gpu_limits::streaming_gpu_limits;

/// The frame-thread CPU every streaming drain together gets in any frame:
/// lightmap, probe and SH, every load's. Not provisional: the owner's.
pub const STREAMING_DRAINS_CPU_CEILING: Duration = Duration::from_millis(4);

/// A resource whose drains the frame bounds, in the order they run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamedDrain {
    Lightmap,
    /// The probe plan and the renderer's probe drain, together.
    Probes,
    Sh,
}

impl StreamedDrain {
    pub const COUNT: usize = 3;
    pub const ALL: [Self; Self::COUNT] = [Self::Lightmap, Self::Probes, Self::Sh];

    /// Its CPU share of a frame.
    pub const fn share(self) -> DrainShare {
        match self {
            Self::Lightmap => LIGHTMAP_DRAIN_SHARE,
            Self::Probes => PROBE_DRAIN_SHARE,
            Self::Sh => SH_DRAIN_SHARE,
        }
    }
}

/// One resource's CPU share of a frame, and the time budget its budgeted
/// steps draw from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrainShare {
    pub cpu: Duration,
    pub budget: Duration,
}

impl DrainShare {
    /// What the share allows a drain's fixed work: all of it outside its
    /// budgeted steps.
    pub const fn fixed_allowance(self) -> Duration {
        self.cpu.saturating_sub(self.budget)
    }
}

pub const LIGHTMAP_DRAIN_SHARE: DrainShare = DrainShare {
    cpu: Duration::from_micros(1_700),
    budget: Duration::from_micros(560),
};
/// The share is the worst probe drain at the largest tile with permits full
/// on the slower measured target, 1.04 ms (Mac, glossy 512 teleport, run 3),
/// plus a quarter (plan.md, *Figures for part 2*). The budget is what is left
/// after the drain's worst work outside its budgeted step (the renderer's
/// probe drain, the landing, and the plan's bookkeeping around its steps):
/// `probe_drain` less the plan's steps, 0.82 ms on the same target and route
/// (the 1660's worst is 0.61; the streaming-frame-bounds brief's plan.md,
/// *Checkpoint 3*).
pub const PROBE_DRAIN_SHARE: DrainShare = DrainShare {
    cpu: Duration::from_micros(1_300),
    budget: Duration::from_micros(480),
};
pub const SH_DRAIN_SHARE: DrainShare = DrainShare {
    cpu: Duration::from_micros(1_000),
    budget: Duration::from_micros(600),
};

/// One drain's frame-thread time, and how much of it its budgeted steps took.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DrainSpend {
    pub total: Duration,
    pub budgeted: Duration,
}

impl DrainSpend {
    fn fixed(self) -> Duration {
        self.total.saturating_sub(self.budgeted)
    }
}

/// The GPU work the running level's drains asked for and landed this frame,
/// where the frame bounds it by count.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct RunningGpuWork {
    lightmap_landed: bool,
    repack_copies: usize,
    growth_layers: PerPool<u32>,
    probes_landed: bool,
    probe_installs: usize,
    sh_bytes: u64,
    sh_copies: u64,
    sh_zeroed: bool,
}

/// What each drain of a frame is taken to cost, by [`StreamedDrain`], in
/// place of its measured time.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScriptedSpend {
    pub running: [DrainSpend; StreamedDrain::COUNT],
    pub beside: [DrainSpend; StreamedDrain::COUNT],
}

/// The frame's ledger. `S` names a load beside the running level: its fixed
/// work is remembered from one of its drains to the next.
///
/// A load's drains record as they end, the running level's first; a load
/// beside then asks what is left before each of its own.
#[derive(Debug)]
pub struct StreamingLedger<S> {
    running: [DrainSpend; StreamedDrain::COUNT],
    beside: [DrainSpend; StreamedDrain::COUNT],
    beside_ran: [bool; StreamedDrain::COUNT],
    gpu: RunningGpuWork,
    /// The load beside, and its last measured fixed work.
    fixed: Option<(S, [Option<Duration>; StreamedDrain::COUNT])>,
    #[cfg(any(test, feature = "test-support"))]
    script: Option<ScriptedSpend>,
}

impl<S> Default for StreamingLedger<S> {
    fn default() -> Self {
        Self {
            running: Default::default(),
            beside: Default::default(),
            beside_ran: Default::default(),
            gpu: RunningGpuWork::default(),
            fixed: None,
            #[cfg(any(test, feature = "test-support"))]
            script: None,
        }
    }
}

impl<S: Copy + PartialEq> StreamingLedger<S> {
    /// A new frame: what an earlier one spent never reaches this one.
    pub fn begin_frame(&mut self) {
        self.running = Default::default();
        self.beside = Default::default();
        self.beside_ran = Default::default();
        self.gpu = RunningGpuWork::default();
    }

    /// Every drain counts as `script` says from now on, in place of its
    /// measured time; `None` measures again.
    #[cfg(any(test, feature = "test-support"))]
    pub fn script(&mut self, script: Option<ScriptedSpend>) {
        self.script = script;
    }

    /// The running level's `drain` ran.
    pub fn record_running(&mut self, drain: StreamedDrain, spend: DrainSpend) {
        #[cfg(any(test, feature = "test-support"))]
        let spend = self
            .script
            .map_or(spend, |script| script.running[drain as usize]);
        add(&mut self.running[drain as usize], spend);
    }

    /// `drain` ran for `load`, beside the running level.
    pub fn record_beside(&mut self, load: S, drain: StreamedDrain, spend: DrainSpend) {
        #[cfg(any(test, feature = "test-support"))]
        let spend = self
            .script
            .map_or(spend, |script| script.beside[drain as usize]);
        add(&mut self.beside[drain as usize], spend);
        self.beside_ran[drain as usize] = true;
        let (of, fixed) = self
            .fixed
            .get_or_insert((load, [None; StreamedDrain::COUNT]));
        if *of != load {
            *of = load;
            *fixed = [None; StreamedDrain::COUNT];
        }
        fixed[drain as usize] = Some(spend.fixed());
    }

    /// The running level's lightmap drain landed a batch, or asked for
    /// copies.
    pub fn record_lightmap_gpu(
        &mut self,
        landed: bool,
        repack_copies: usize,
        growth_layers: PerPool<u32>,
    ) {
        self.gpu.lightmap_landed |= landed;
        self.gpu.repack_copies += repack_copies;
        self.gpu.growth_layers.lightmap += growth_layers.lightmap;
        self.gpu.growth_layers.mask += growth_layers.mask;
    }

    /// The running level's probe drain landed a batch, or asked for installs.
    pub fn record_probe_gpu(&mut self, landed: bool, installs: usize) {
        self.gpu.probes_landed |= landed;
        self.gpu.probe_installs += installs;
    }

    /// The running level's SH drain landed this much, and `zeroes` says
    /// whether it asked for a zeroing job.
    pub fn record_sh_gpu(&mut self, bytes: u64, copies: u64, zeroes: bool) {
        self.gpu.sh_bytes += bytes;
        self.gpu.sh_copies += copies;
        self.gpu.sh_zeroed |= zeroes;
    }

    /// A resize step of a load beside moved on outside that load's drain, for
    /// `time` of frame work. It says nothing of what the drain costs.
    pub fn record_awaited_step(&mut self, drain: StreamedDrain, time: Duration) {
        let spend = DrainSpend {
            total: time,
            budgeted: Duration::ZERO,
        };
        add(&mut self.beside[drain as usize], spend);
    }

    /// Whether `drain` of a load beside the running level ran this frame.
    pub fn ran_beside(&self, drain: StreamedDrain) -> bool {
        self.beside_ran[drain as usize]
    }

    /// The time of the running level's drains ahead of its SH drain, which a
    /// raised SH budget leaves out of the drains' one ceiling.
    pub fn ahead_of_sh(&self) -> Duration {
        self.running[StreamedDrain::Lightmap as usize]
            .total
            .saturating_add(self.running[StreamedDrain::Probes as usize].total)
    }

    /// The time `drain` may spend in its budgeted steps for `load`, beside
    /// the running level, or `None` when the frame has no room for the
    /// drain's fixed work: it does not run at all.
    ///
    /// The least of what the running level left of the resource's budget, of
    /// its CPU share past the fixed work, and of the frame's one ceiling past
    /// it. The fixed work is `load`'s last measured, never more than the
    /// share's own allowance for it, and the room test takes each of `load`'s
    /// earlier drains at no more than its share: no slow drain of its own
    /// keeps the next from running, so a frame the running level leaves idle
    /// runs every one.
    fn time_left(&self, load: S, drain: StreamedDrain) -> Option<Duration> {
        let share = drain.share();
        let running = self.running[drain as usize];
        let fixed = self
            .fixed
            .filter(|(of, _)| *of == load)
            .and_then(|(_, fixed)| fixed[drain as usize])
            .unwrap_or(share.fixed_allowance())
            .min(share.fixed_allowance());
        let share_left = share.cpu.saturating_sub(running.total);
        let after_running = STREAMING_DRAINS_CPU_CEILING.saturating_sub(sum(&self.running));
        let earlier_within_share = StreamedDrain::ALL
            .into_iter()
            .map(|earlier| self.beside[earlier as usize].total.min(earlier.share().cpu))
            .fold(Duration::ZERO, Duration::saturating_add);
        if share_left < fixed || after_running.saturating_sub(earlier_within_share) < fixed {
            return None;
        }
        let ceiling_left = after_running.saturating_sub(sum(&self.beside));
        Some(
            share
                .budget
                .saturating_sub(running.budgeted)
                .min(share_left - fixed)
                .min(ceiling_left.saturating_sub(fixed)),
        )
    }

    /// What `load`'s lightmap drain runs on this frame; `None`: it does not.
    pub fn lightmap_left(&self, load: S) -> Option<LightmapLeft> {
        let time = self.time_left(load, StreamedDrain::Lightmap)?;
        Some(self.lightmap_left_in(time))
    }

    /// What the running level left of the lightmap's counts, for a drain with
    /// `time`.
    pub fn lightmap_left_in(&self, time: Duration) -> LightmapLeft {
        let limits = streaming_gpu_limits();
        let layers = |used: u32| limits.growth_layers_per_drain.saturating_sub(used);
        LightmapLeft {
            time,
            lands: !self.gpu.lightmap_landed,
            repack_copies: limits
                .repack_copies_per_drain
                .saturating_sub(self.gpu.repack_copies),
            growth_layers: PerPool {
                lightmap: layers(self.gpu.growth_layers.lightmap),
                mask: layers(self.gpu.growth_layers.mask),
            },
        }
    }

    /// What `load`'s probe plan and drain run on this frame; `None`: neither
    /// does.
    pub fn probes_left(&self, load: S) -> Option<ProbeLeft> {
        let time = self.time_left(load, StreamedDrain::Probes)?;
        Some(ProbeLeft {
            time,
            lands: !self.gpu.probes_landed,
            installs: streaming_gpu_limits()
                .probe_installs_per_drain
                .saturating_sub(self.gpu.probe_installs),
        })
    }

    /// What `load`'s SH drain runs on this frame; `None`: it does not.
    pub fn sh_left(&self, load: S) -> Option<ShLeft> {
        let time = self.time_left(load, StreamedDrain::Sh)?;
        Some(self.sh_left_in(time))
    }

    /// What the running level left of SH's counts, for a drain with `time`.
    pub fn sh_left_in(&self, time: Duration) -> ShLeft {
        ShLeft {
            time,
            landed_bytes: self.gpu.sh_bytes,
            landed_copies: self.gpu.sh_copies,
            zeroes: !self.gpu.sh_zeroed,
        }
    }
}

fn add(total: &mut DrainSpend, spend: DrainSpend) {
    total.total = total.total.saturating_add(spend.total);
    total.budgeted = total.budgeted.saturating_add(spend.budgeted);
}

fn sum(spends: &[DrainSpend; StreamedDrain::COUNT]) -> Duration {
    spends
        .iter()
        .fold(Duration::ZERO, |sum, spend| sum.saturating_add(spend.total))
}

#[cfg(test)]
#[path = "streaming_ledger_tests.rs"]
mod tests;
