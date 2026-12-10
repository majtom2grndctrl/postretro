//! The probe session's renderer handoff: one batch per drain for its load's
//! pools, and the controller kept equal to what the pools hold whatever the
//! renderer answers.
//! See: context/lib/rendering_pipeline.md §4 (Planned reflection-probe residency)

use postretro_level_format::reflection_probes::{ReflectionProbeClass, ReflectionProbeRecord};
use postretro_renderer::{
    ReflectionProbeClassDrain, ReflectionProbeDrainBatch, ReflectionProbeDrainError,
    ReflectionProbeDrainOutcome, ReflectionProbeInstall,
};

use super::{PendingProbeDrain, ProbeStreamingSession};

/// What a failed renderer probe drain means for the level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProbeRendererFailure {
    /// The active level holds no streamed probe pools: the session has no
    /// pool to fill. The level stops streaming its probes.
    NotStreaming,
    /// The renderer refused the batch whole and wrote nothing (another
    /// load's pools, or a record whose bytes do not fit its pool). The
    /// controller takes the drain back; its installs are read again.
    RolledBack,
}

impl ProbeRendererFailure {
    pub(crate) fn of(error: &ReflectionProbeDrainError) -> Self {
        match error {
            ReflectionProbeDrainError::NotStreaming => Self::NotStreaming,
            ReflectionProbeDrainError::StaleSet { .. }
            | ReflectionProbeDrainError::InvalidBatch(_) => Self::RolledBack,
        }
    }
}

impl ProbeStreamingSession {
    /// Hands the parked drain to `install` (the renderer's probe drain) as
    /// one batch for this session's load, its installs' records read from
    /// `records` (the level's section 54 records), and applies the result.
    /// `None` when no drain is parked.
    ///
    /// A refused install returns to non-resident. A refused batch is taken
    /// back whole: installs non-resident, evictions resident again with their
    /// hysteresis, so the controller never believes a probe resident that no
    /// slot holds.
    pub(crate) fn drain_to_renderer(
        &mut self,
        records: &[ReflectionProbeRecord],
        install: impl FnOnce(
            &ReflectionProbeDrainBatch,
        ) -> Result<ReflectionProbeDrainOutcome, ReflectionProbeDrainError>,
    ) -> Option<
        Result<ReflectionProbeDrainOutcome, (ProbeRendererFailure, ReflectionProbeDrainError)>,
    > {
        let PendingProbeDrain {
            plans,
            installs,
            mode,
        } = self.awaiting_renderer.take()?;
        let result = match self.set {
            Some(set) => {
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
                        // The controller committed it resident; no slot
                        // will hold it, so it returns to non-resident.
                        if !self.missing_record_warned {
                            self.missing_record_warned = true;
                            log::warn!(
                                "[Probe streaming] {class} probe {probe} has no record; its \
                                 install is taken back (warned once per session)"
                            );
                        }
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
                install(&ReflectionProbeDrainBatch { set, mode, classes })
            }
            None => Err(ReflectionProbeDrainError::NotStreaming),
        };
        Some(match result {
            Ok(outcome) => {
                self.consecutive_rolled_back_drains = 0;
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
                Ok(outcome)
            }
            Err(error) => {
                for class in ReflectionProbeClass::ALL {
                    self.controller.roll_back_drain(class, &plans[class]);
                }
                let failure = ProbeRendererFailure::of(&error);
                if failure == ProbeRendererFailure::RolledBack {
                    self.rolled_back_drains += 1;
                    self.consecutive_rolled_back_drains += 1;
                    if self.rolled_back_drains == 1 {
                        log::warn!(
                            "[Probe streaming] renderer drain failed and was rolled back: \
                             {error}; its records will be read again"
                        );
                    }
                }
                Err((failure, error))
            }
        })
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
