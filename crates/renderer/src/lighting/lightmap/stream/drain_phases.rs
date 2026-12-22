// Where a lightmap drain's frame-thread time outside its budgeted steps goes, by phase.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency) · §12 (Camera-Route Playback)

use std::time::Instant;

use postretro_render_cpu::lightmap_pool::DrainSteps;

use super::LightmapStreamState;

/// A phase of a lightmap drain's fixed work. The phases are exclusive and
/// leave out the budgeted steps, so with those steps they cover a drain that
/// succeeds, from its validation to its outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightmapDrainPhase {
    /// Built batches taken from the stream thread and submitted, with the
    /// frame's upload batch the queue flushes ahead of its first submit.
    Submit,
    /// What a landed batch makes true: installs, holds, a generation's swap.
    StreamLand,
    /// A pool generation's release, and the growth and repack jobs handed to
    /// and taken from their threads.
    PoolGrowth,
    /// The batch's target units applied: the time slices are sized by.
    Targets,
    /// Planning outside the target units and the budgeted steps.
    Plan,
    /// The plan checked and handed to the stream thread.
    StreamSend,
    /// The outcome built, and the payloads the drain did not place dropped.
    Outcome,
    /// The rest: validation, payload checks and counting.
    Other,
}

impl LightmapDrainPhase {
    pub const COUNT: usize = 8;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Submit,
        Self::StreamLand,
        Self::PoolGrowth,
        Self::Targets,
        Self::Plan,
        Self::StreamSend,
        Self::Outcome,
        Self::Other,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Submit => "submit",
            Self::StreamLand => "stream_land",
            Self::PoolGrowth => "pool_growth",
            Self::Targets => "targets",
            Self::Plan => "plan",
            Self::StreamSend => "stream_send",
            Self::Outcome => "outcome",
            Self::Other => "other",
        }
    }
}

impl LightmapStreamState {
    /// Start the drain's phase clock. Only dev-tools builds and tests read
    /// it: elsewhere no phase is timed.
    pub(super) fn open_phases(&mut self) {
        self.phase_mark = cfg!(any(test, feature = "dev-tools")).then(Instant::now);
    }

    /// Nanoseconds since the last mark, which moves to now; `None` untimed.
    fn lap(&mut self) -> Option<u64> {
        let mark = self.phase_mark.as_mut()?;
        let now = Instant::now();
        let ns = now.duration_since(*mark).as_nanos();
        *mark = now;
        Some(u64::try_from(ns).unwrap_or(u64::MAX))
    }

    /// Charge the time since the last mark to `phase`.
    pub(super) fn end_phase(&mut self, phase: LightmapDrainPhase) {
        if let Some(ns) = self.lap() {
            self.counters.phase_ns[phase as usize] += ns;
        }
    }

    /// Charge the model's planning since the last mark: its target units to
    /// `Targets`, its budgeted steps to none, the rest to `Plan`.
    pub(super) fn end_plan_phase(&mut self) {
        let Some(ns) = self.lap() else {
            return;
        };
        let steps = self.model.drain_steps();
        let phases = &mut self.counters.phase_ns;
        phases[LightmapDrainPhase::Targets as usize] += steps.target_apply_wall_ns;
        phases[LightmapDrainPhase::Plan as usize] += plan_ns(ns, &steps);
    }
}

/// Planning's own share of `ns`.
fn plan_ns(ns: u64, steps: &DrainSteps) -> u64 {
    let apart = steps
        .ns
        .iter()
        .fold(steps.target_apply_wall_ns, |sum, &step| {
            sum.saturating_add(step)
        });
    ns.saturating_sub(apart)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Target units and budgeted steps are timed apart, so planning's phase
    // holds neither, and coarse clocks never take it below zero.
    #[test]
    fn plan_leaves_out_target_units_and_budgeted_steps() {
        let mut steps = DrainSteps {
            target_apply_wall_ns: 200,
            ..DrainSteps::default()
        };
        steps.ns[0] = 100;
        steps.ns[1] = 300;
        assert_eq!(plan_ns(1_000, &steps), 400);
        assert_eq!(plan_ns(500, &steps), 0);
    }

    #[test]
    fn phases_index_and_label_in_order() {
        let mut labels: Vec<_> = LightmapDrainPhase::ALL.iter().map(|p| p.label()).collect();
        for (index, phase) in LightmapDrainPhase::ALL.into_iter().enumerate() {
            assert_eq!(phase as usize, index);
        }
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), LightmapDrainPhase::COUNT);
    }
}
