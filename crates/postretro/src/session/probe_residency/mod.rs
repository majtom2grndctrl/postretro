//! Session-owned reflection-probe streaming: the controller, its reads on the
//! shared issuer, its share of the shared drain, and the renderer handoff.
//! See: context/lib/rendering_pipeline.md §4 (Planned reflection-probe residency)

mod level;
#[cfg(test)]
mod mode_tests;
// Capture's synchronous preload; tests drive it too.
#[cfg(any(test, feature = "capture"))]
mod preload;
#[cfg(test)]
mod preload_tests;
mod renderer_drain;
#[cfg(test)]
mod settle_tests;
#[cfg(test)]
pub(crate) mod stress_heavy_tests;
#[cfg(test)]
mod test_fixture;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod wire_gate_tests;

use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Weak};

use anyhow::{Result, bail};
use postretro_level_format::reflection_probes::ReflectionProbeClass;
use postretro_level_loader::ReflectionProbeStreamSource;
use postretro_render_cpu::reflection_probe_pool::{ProbeInstallMode, class_ceiling};
use postretro_renderer::LevelSetId;

pub(crate) use level::{ProbeLevelData, ProbeLevelView};
#[cfg(any(test, feature = "capture"))]
pub(crate) use preload::{ProbePreloadSummary, preload_probes};
pub(crate) use renderer_drain::ProbeRendererFailure;

use crate::probe_streaming::ProbeStreamingError;
use crate::probe_streaming::controller::{ProbeDemandFrame, ProbeResidencyController};
use crate::probe_streaming::drain::ProbeDrainPlan;
use crate::probe_streaming::reads::{ProbeReads, ReadyRecord};
use crate::probe_streaming::route::{
    ProbeCompletion, ProbeReadRoute, ProbeRouteLedger, probe_route,
};
use crate::probe_streaming::tables::PerClass;
use crate::sh_streaming::generation::{GenerationClock, ProcessGenerationClock};
use crate::streaming::issuer::{ReadIssuer, ReadRoute};
use crate::streaming::request::ReadIdentity;
use crate::streaming::shared_drain::SharedDrain;
use crate::streaming::target_set::TargetSet;

/// One drain's plans and the read records its installs carry, waiting for
/// the renderer's probe drain.
#[derive(Debug)]
pub(crate) struct PendingProbeDrain {
    pub(crate) plans: PerClass<ProbeDrainPlan>,
    /// The records of every planned install, both classes.
    pub(crate) installs: Vec<ReadyRecord>,
    pub(crate) mode: ProbeInstallMode,
}

/// Reflection-probe residency for one loaded level. Its pools belong to the
/// load `set`: every batch it sends names it, and the renderer refuses a
/// batch for another load's pools.
pub(crate) struct ProbeStreamingSession {
    /// The loaded source this session streams; the route holds its own.
    source: Arc<ReflectionProbeStreamSource>,
    set: Option<LevelSetId>,
    controller: ProbeResidencyController,
    targets: Arc<TargetSet>,
    ledger: Arc<ProbeRouteLedger>,
    completions: Receiver<ProbeCompletion>,
    /// Handed to the level-scope issuer when it spawns.
    route: Option<ProbeReadRoute>,
    reads: ProbeReads,
    /// The latest drain's plans, waiting for the renderer. While it waits no
    /// further drain is planned.
    awaiting_renderer: Option<PendingProbeDrain>,
    rolled_back_drains: u64,
    consecutive_rolled_back_drains: u32,
    /// An install with no record has been logged: it is taken back on every
    /// drain that meets one, but warns once per session.
    missing_record_warned: bool,
    /// The level declined probe streaming while the issuer still delivers
    /// into this session: it stays parked, inert, for the rest of the level.
    declined: bool,
}

impl std::fmt::Debug for ProbeStreamingSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProbeStreamingSession")
            .field("set", &self.set)
            .field("route_spawned", &self.route.is_none())
            .field("declined", &self.declined)
            .finish_non_exhaustive()
    }
}

impl ProbeStreamingSession {
    /// The session over a load's decoded data, for the pools of load `set`
    /// (`None` before a renderer holds the level: its batches then go
    /// nowhere and the session declines). Warns once, here at load, when an
    /// `all-resident` request passed a class's ceiling and the level streams.
    pub(crate) fn new(
        data: ProbeLevelData,
        section: &postretro_level_format::reflection_probes::ReflectionProbesSection,
        set: Option<LevelSetId>,
    ) -> Result<Self> {
        let generation = ProcessGenerationClock
            .take_generation()
            .filter(|&generation| generation != 0)
            .ok_or_else(|| {
                anyhow::anyhow!("[Probe streaming] residency generation is exhausted")
            })?;
        let ProbeLevelData { source, tables } = data;
        for class in ReflectionProbeClass::ALL {
            let count = source.past_ceiling(class);
            if count > 0 {
                log::warn!(
                    "[Probe streaming] all-resident was requested, but the level's {count} \
                     {class} probes pass the {} {class} ceiling; both pools stream",
                    class_ceiling(class)
                );
            }
        }
        let identity = ReadIdentity {
            generation,
            content_tag: source.content_tag(),
            item_hash: [0; 32],
        };
        let reads = ProbeReads::new(&section.probes, identity);
        let targets = Arc::new(TargetSet::new(reads.key_count()));
        let ledger = Arc::new(ProbeRouteLedger::default());
        let (route, completions) = probe_route(
            Arc::clone(&source),
            Arc::clone(&targets),
            Arc::clone(&ledger),
        );
        Ok(Self {
            source,
            set,
            controller: ProbeResidencyController::new(tables),
            targets,
            ledger,
            completions,
            route: Some(route),
            reads,
            awaiting_renderer: None,
            rolled_back_drains: 0,
            consecutive_rolled_back_drains: 0,
            missing_record_warned: false,
            declined: false,
        })
    }

    pub(crate) fn is_for(&self, source: &Arc<ReflectionProbeStreamSource>) -> bool {
        Arc::ptr_eq(&self.source, source)
    }

    /// The streamed source's identity, without keeping it alive.
    pub(crate) fn source_identity(&self) -> Weak<ReflectionProbeStreamSource> {
        Arc::downgrade(&self.source)
    }

    /// The route for the level-scope issuer; `None` once taken.
    pub(crate) fn take_route(&mut self) -> Option<Box<dyn ReadRoute>> {
        self.route
            .take()
            .map(|route| Box::new(route) as Box<dyn ReadRoute>)
    }

    /// Whether this session still waits for an issuer to read through.
    pub(crate) fn has_route(&self) -> bool {
        self.route.is_some()
    }

    /// The issuer is being replaced while this session lives on (only SH
    /// changed): reads in flight return to absent and are made again on the
    /// next issuer; ready records and residency stay. Returns the old
    /// completion queue and its ledger, which the retiring issuer may still
    /// deliver into.
    pub(crate) fn detach_from_issuer(
        &mut self,
    ) -> (Receiver<ProbeCompletion>, Arc<ProbeRouteLedger>) {
        let (route, completions) = probe_route(
            Arc::clone(&self.source),
            Arc::clone(&self.targets),
            Arc::clone(&self.ledger),
        );
        self.route = Some(route);
        self.reads.cancel_in_flight();
        (
            std::mem::replace(&mut self.completions, completions),
            Arc::clone(&self.ledger),
        )
    }

    /// First half of this frame's drain: demand from `frame` (the main view's
    /// cells, never the planar mirror's alone), completed reads taken, and
    /// ready records offered to `drain`. `None` without a camera cell: demand
    /// holds. While settling, every drawn probe is demanded as visible and
    /// no miss counts.
    pub(crate) fn begin_drain(
        &mut self,
        frame: Option<ProbeDemandFrame<'_>>,
        settling: bool,
        monotonic_seconds: f64,
        drain: &mut SharedDrain,
    ) -> Result<()> {
        if let Some(frame) = frame {
            self.controller.set_full_demand(settling);
            self.controller
                .update(frame, monotonic_seconds)
                .map_err(probe_error)?;
            self.publish_targets();
        }
        loop {
            match self.completions.try_recv() {
                Ok(completion) => {
                    let charged = self.reads.admit(completion, &self.controller);
                    self.ledger.release(charged);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) if self.route.is_none() => {
                    bail!("[Probe streaming] completion queue disconnected")
                }
                Err(TryRecvError::Disconnected) => break,
            }
        }
        self.reads.offer(&self.controller, drain);
        Ok(())
    }

    /// Second half: the admitted records and every pool's departures become
    /// this drain's plans, parked for the renderer, then new reads go to the
    /// issuer. `scene_time` is the current frame's scene clock (its frame
    /// uniforms' `time`): an install in play fades in from weight 0 on the
    /// frame that first draws it. A settling install draws at full weight.
    pub(crate) fn finish_drain(
        &mut self,
        drain: &SharedDrain,
        issuer: Option<&ReadIssuer>,
        settling: bool,
        scene_time: f32,
    ) -> Result<()> {
        if self.awaiting_renderer.is_none() {
            let mut admitted = self.reads.take_admitted(drain);
            let plans = PerClass {
                water: self.plan_class(ReflectionProbeClass::Water, &admitted),
                world: self.plan_class(ReflectionProbeClass::World, &admitted),
            };
            admitted.retain(|record| plans[record.class()].install.contains(&record.probe()));
            let work = ReflectionProbeClass::ALL
                .into_iter()
                .any(|class| !plans[class].install.is_empty() || !plans[class].evict.is_empty());
            if work {
                self.awaiting_renderer = Some(PendingProbeDrain {
                    plans,
                    installs: admitted,
                    mode: if settling {
                        ProbeInstallMode::Settled
                    } else {
                        ProbeInstallMode::Play { scene_time }
                    },
                });
            }
        }
        if let Some(issuer) = issuer {
            let source = &self.source;
            self.reads
                .request(
                    &self.controller,
                    &|class, tile| source.tile_ranges(class, tile),
                    &mut |request| issuer.submit(request),
                )
                .map_err(|error| anyhow::anyhow!("[Probe streaming] {error}"))?;
        }
        Ok(())
    }

    fn plan_class(
        &mut self,
        class: ReflectionProbeClass,
        admitted: &[ReadyRecord],
    ) -> ProbeDrainPlan {
        let ready: Vec<u32> = admitted
            .iter()
            .filter(|record| record.class() == class)
            .map(ReadyRecord::probe)
            .collect();
        self.controller.plan_drain(class, &ready)
    }

    /// Publishes every admitted probe of both classes, with its live class,
    /// to the route's targets: the issuer cancels a read whose record left.
    fn publish_targets(&self) {
        let controller = &self.controller;
        self.targets
            .publish(ReflectionProbeClass::ALL.into_iter().flat_map(|class| {
                controller
                    .target_classes(class)
                    .map(move |(probe, drain_class)| {
                        (
                            crate::probe_streaming::reads::key_of(class, probe),
                            drain_class,
                        )
                    })
            }));
    }

    /// The level declined probe streaming but the running issuer still
    /// delivers into this session: it stays parked for the rest of the level,
    /// untargeted and holding no record. Probes already resident keep their
    /// whole records and draw; no more install or evict.
    pub(crate) fn park_declined(&mut self) {
        self.declined = true;
        self.awaiting_renderer = None;
        self.reads.release_ready();
        self.reads.cancel_in_flight();
        self.targets.publish([]);
    }

    /// A parked session's sink: releases whatever the issuer still delivers.
    pub(crate) fn drain_declined_completions(&mut self) {
        while let Ok(completion) = self.completions.try_recv() {
            self.ledger.release(completion.charged_bytes);
        }
    }

    pub(crate) fn is_declined(&self) -> bool {
        self.declined
    }

    pub(crate) fn controller(&self) -> &ProbeResidencyController {
        &self.controller
    }

    #[cfg(test)]
    pub(crate) fn ledger(&self) -> &Arc<ProbeRouteLedger> {
        &self.ledger
    }

    /// Tile bytes this session holds: records read and not yet installed or
    /// dropped, plus a drain's records waiting for the renderer.
    #[cfg(test)]
    pub(crate) fn tile_bytes_in_hand(&self) -> u64 {
        self.reads.ready_bytes()
            + self.awaiting_renderer.as_ref().map_or(0, |pending| {
                pending.installs.iter().map(ReadyRecord::bytes).sum()
            })
    }

    #[cfg(test)]
    pub(crate) fn reads(&self) -> &ProbeReads {
        &self.reads
    }

    /// Drops everything but the source, which the retiring issuer's route
    /// may still read through until its thread joins.
    pub(crate) fn into_retained_source(self) -> Arc<ReflectionProbeStreamSource> {
        self.source
    }
}

fn probe_error(error: ProbeStreamingError) -> anyhow::Error {
    anyhow::Error::new(error).context("[Probe streaming] demand update")
}
