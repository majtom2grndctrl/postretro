//! The probe session's renderer handoff: one drain every frame for its
//! load's pools, its own batch asked for and earlier ones landed, and the
//! controller kept equal to what the pools hold whatever the renderer answers.
//! See: context/lib/rendering_pipeline.md §4 (Reflection-probe residency)

use postretro_level_format::reflection_probes::{ReflectionProbeClass, ReflectionProbeRecord};
use postretro_level_loader::{DrainBounds, ProbeLeft};
use postretro_render_cpu::reflection_probe_pool::ProbeInstallMode;
use postretro_renderer::{
    ReflectionProbeClassDrain, ReflectionProbeDrainBatch, ReflectionProbeDrainError,
    ReflectionProbeDrainOutcome, ReflectionProbeDrainReport, ReflectionProbeInstall,
    ReflectionProbeStreamFailed,
};

use super::{PendingProbeDrain, ProbeStreamingSession};
use crate::probe_streaming::drain::ProbeDrainPlan;
use crate::probe_streaming::reads::ReadyRecord;
use crate::probe_streaming::tables::PerClass;
use crate::streaming::load::LoadRank;

/// What a failed renderer probe drain means for the level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProbeRendererFailure {
    /// The level's set holds no streamed probe pools: the session has no
    /// pool to fill. The level stops streaming its probes.
    NotStreaming,
    /// The set the batch named is gone, whose session its owner retires. Says
    /// nothing of the level's probes, so the session neither declines nor
    /// counts a failed drain. The controller takes the drain back.
    SetGone,
    /// The renderer refused the batch whole and placed none of it (a record
    /// whose bytes do not fit its pool). The controller takes the drain back;
    /// its installs are read again.
    RolledBack,
}

impl ProbeRendererFailure {
    pub(crate) fn of(error: &ReflectionProbeDrainError) -> Self {
        match error {
            ReflectionProbeDrainError::NotStreaming => Self::NotStreaming,
            ReflectionProbeDrainError::UnknownSet(_) => Self::SetGone,
            ReflectionProbeDrainError::InvalidBatch(_) => Self::RolledBack,
        }
    }
}

/// What the renderer did with a planned drain; `None` when the frame planned
/// nothing.
pub(crate) type ProbeDrainAnswer =
    Option<Result<ReflectionProbeDrainOutcome, (ProbeRendererFailure, ReflectionProbeDrainError)>>;

/// How the probes a frame lands start their fade. `scene_time` is the frame's
/// `script_time`, which its uniforms carry: in play a probe fades in from
/// weight 0 on the frame that first draws it. A settling drain's probes draw at
/// full weight, and so do all of a load beside the running level: none is drawn
/// before that load commits, when the scene clock may restart below any stamp
/// taken here.
pub(crate) fn landing_mode(rank: LoadRank, settling: bool, scene_time: f64) -> ProbeInstallMode {
    if settling || rank == LoadRank::Beside {
        ProbeInstallMode::Settled
    } else {
        ProbeInstallMode::Play {
            scene_time: scene_time as f32,
        }
    }
}

impl ProbeStreamingSession {
    /// Runs the frame's renderer drain through `drain`, whether or not this
    /// frame planned one, since earlier batches land in it: hands over the
    /// parked drain as one batch for this session's load (an empty one when
    /// none is parked), its installs' records read from `records` (the
    /// level's section 54 records), and applies the result. `mode` is this
    /// frame's ([`landing_mode`]) and `bounds` the ones its plan ran on.
    ///
    /// A refused install returns to unplanned. A refused batch is taken back
    /// whole: installs unplanned, evictions as they were, so the controller
    /// never believes in a probe no slot holds. Then each landed install
    /// frees its permit, and one whose entry was written becomes landed. An
    /// `Err` is the probe stream's, and fatal: nothing is taken back.
    pub(crate) fn drain_to_renderer(
        &mut self,
        records: &[ReflectionProbeRecord],
        mode: ProbeInstallMode,
        bounds: DrainBounds<ProbeLeft>,
        drain: impl FnOnce(
            ReflectionProbeDrainBatch,
        ) -> Result<ReflectionProbeDrainReport, ReflectionProbeStreamFailed>,
    ) -> Result<ProbeDrainAnswer, ReflectionProbeStreamFailed> {
        let pending = self.awaiting_renderer.take();
        let (plans, classes) = match pending {
            Some(PendingProbeDrain { plans, installs }) => {
                let classes = self.batch_classes(&plans, installs, records);
                (Some(plans), classes)
            }
            None => (None, Vec::new()),
        };
        let sent: usize = classes.iter().map(|class| class.installs.len()).sum();
        let ReflectionProbeDrainReport { outcome, landed } = drain(ReflectionProbeDrainBatch {
            set: self.set,
            mode,
            bounds,
            classes,
        })?;
        let answer = plans.map(|plans| match outcome {
            Ok(outcome) => {
                self.apply_outcome(&outcome);
                Ok(outcome)
            }
            Err(error) => {
                self.reads.release_placed(sent);
                Err(self.roll_back(&plans, error))
            }
        });
        self.reads.release_placed(landed.len());
        for probe in landed.iter().filter(|probe| probe.shown) {
            self.controller.mark_landed(probe.class, probe.probe);
        }
        Ok(answer)
    }

    /// The batch's classes: each plan's evictions, and its installs with
    /// their records. An install with no record is taken back here.
    fn batch_classes(
        &mut self,
        plans: &PerClass<ProbeDrainPlan>,
        installs: Vec<ReadyRecord>,
        records: &[ReflectionProbeRecord],
    ) -> Vec<ReflectionProbeClassDrain> {
        let mut classes: Vec<ReflectionProbeClassDrain> = ReflectionProbeClass::ALL
            .into_iter()
            .map(|class| ReflectionProbeClassDrain {
                class,
                evict: plans[class].evict.clone(),
                installs: Vec::new(),
            })
            .collect();
        for record in installs {
            let probe = record.probe();
            let class = record.class();
            let Some(stored) = records.get(probe as usize) else {
                // The controller planned it; no slot will hold it, so it
                // returns to unplanned.
                if !self.missing_record_warned {
                    self.missing_record_warned = true;
                    log::warn!(
                        "[Probe streaming] {class} probe {probe} has no record; its install is \
                         taken back (warned once per session)"
                    );
                }
                self.reads.release_placed(1);
                self.controller.roll_back_installs(class, &[probe]);
                continue;
            };
            classes[class_index(class)]
                .installs
                .push(ReflectionProbeInstall {
                    probe,
                    record: *stored,
                    colour: record.colour,
                    distance: record.distance,
                });
        }
        classes.retain(|drain| !drain.evict.is_empty() || !drain.installs.is_empty());
        classes
    }

    /// The renderer placed the batch, but for the installs its slot maps
    /// refused, which are read again.
    fn apply_outcome(&mut self, outcome: &ReflectionProbeDrainOutcome) {
        self.consecutive_rolled_back_drains = 0;
        self.reads.release_placed(outcome.refused.len());
        for class in ReflectionProbeClass::ALL {
            let refused: Vec<u32> = outcome
                .refused
                .iter()
                .filter(|(refused_class, _)| *refused_class == class)
                .map(|&(_, probe)| probe)
                .collect();
            if !refused.is_empty() {
                log::warn!(
                    "[Probe streaming] the renderer's {class} pool refused {} planned \
                     install(s); they are read again",
                    refused.len()
                );
                self.controller.roll_back_installs(class, &refused);
            }
        }
    }

    /// Takes a refused drain's plans back, its permits already freed.
    fn roll_back(
        &mut self,
        plans: &PerClass<ProbeDrainPlan>,
        error: ReflectionProbeDrainError,
    ) -> (ProbeRendererFailure, ReflectionProbeDrainError) {
        for class in ReflectionProbeClass::ALL {
            self.controller.roll_back_drain(class, &plans[class]);
        }
        let failure = ProbeRendererFailure::of(&error);
        if failure == ProbeRendererFailure::RolledBack {
            self.rolled_back_drains += 1;
            self.consecutive_rolled_back_drains += 1;
            if self.rolled_back_drains == 1 {
                log::warn!(
                    "[Probe streaming] renderer drain failed and was rolled back: {error}; its \
                     records will be read again"
                );
            }
        }
        (failure, error)
    }

    /// Rolled-back drains since the renderer last returned an outcome.
    pub(crate) fn consecutive_rolled_back_drains(&self) -> u32 {
        self.consecutive_rolled_back_drains
    }
}

fn class_index(class: ReflectionProbeClass) -> usize {
    match class {
        ReflectionProbeClass::Water => 0,
        ReflectionProbeClass::World => 1,
    }
}

#[cfg(test)]
mod tests {
    use postretro_render_cpu::reflection_probe_pool::probe_install_fade;

    use super::*;

    // In play the fade starts on the scene clock its shader reads. A settling
    // probe, or any of a load no frame draws yet, is at full weight whatever
    // that clock reads at the commit, a restart included.
    #[test]
    fn a_landed_probe_fades_only_when_a_frame_already_draws_its_load() {
        let fade = |rank, settling, landed_at, drawn_at| {
            probe_install_fade(
                landing_mode(rank, settling, landed_at).install_time(),
                drawn_at,
            )
        };
        assert_eq!(fade(LoadRank::Running, false, 2.0, 2.0), 0.0);
        assert_eq!(fade(LoadRank::Running, false, 2.0, 2.125), 0.5);
        assert_eq!(fade(LoadRank::Running, true, 0.0, 0.0), 1.0);
        // Its load ran beside another level and settles behind a loading screen.
        assert_eq!(fade(LoadRank::Running, true, 300.0, 0.0), 1.0);
        for settling in [false, true] {
            assert_eq!(fade(LoadRank::Beside, settling, 300.0, 0.0), 1.0);
        }
    }
}
