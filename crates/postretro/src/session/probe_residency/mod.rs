//! Session-owned reflection-probe streaming: the controller, its reads on the
//! shared issuer, its share of the shared drain, and the renderer handoff.
//! See: context/lib/rendering_pipeline.md §4 (Reflection-probe residency)

#[cfg(test)]
mod beside_tests;
mod level;
#[cfg(test)]
mod mode_tests;
#[cfg(test)]
mod plan_budget_tests;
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
pub(crate) mod test_fixture;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod wire_gate_tests;

use std::sync::mpsc::Receiver;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use anyhow::Result;
use postretro_level_format::reflection_probes::ReflectionProbeClass;
use postretro_level_loader::{DrainBounds, ProbeLeft, ReflectionProbeStreamSource};
use postretro_render_cpu::reflection_probe_pool::class_ceiling;
use postretro_render_cpu::streaming_ledger::DrainSpend;
use postretro_renderer::LevelSetId;

pub(crate) use level::{ProbeLevelData, ProbeLevelView};
#[cfg(any(test, feature = "capture"))]
pub(crate) use preload::{PreloadedProbes, ProbePreloadSummary, preload_probes};
pub(crate) use renderer_drain::{ProbeDrainAnswer, ProbeRendererFailure, landing_mode};

use crate::probe_streaming::controller::{ProbeDemandFrame, ProbeResidencyController};
use crate::probe_streaming::drain::ProbeDrainPlan;
use crate::probe_streaming::plan_budget::{
    ProbePlanBudget, ProbePlanCounters, ProbePlanLimits, probe_plan_budget, probe_plan_limits,
};
use crate::probe_streaming::reads::{ProbeReads, ReadyRecord};
use crate::probe_streaming::route::{
    ProbeCompletion, ProbeReadRoute, ProbeRouteLedger, probe_route,
};
use crate::probe_streaming::tables::PerClass;
use crate::probe_streaming::{MAX_PROBE_STREAM_PERMITS, ProbeStreamingError};
use crate::sh_streaming::generation::{GenerationClock, ProcessGenerationClock};
use crate::streaming::issuer::ReadRouteHandle;
use crate::streaming::load::StreamLoad;
use crate::streaming::request::{ReadIdentity, StreamResource};
use crate::streaming::shared_drain::{LoadOffers, LoadShare};
use crate::streaming::stream_io::StreamIo;
use crate::streaming::target_set::TargetSet;

/// One drain's plans and the read records its installs carry, waiting for
/// the frame's renderer drain.
#[derive(Debug)]
pub(crate) struct PendingProbeDrain {
    pub(crate) plans: PerClass<ProbeDrainPlan>,
    /// The records of every planned install, both classes.
    pub(crate) installs: Vec<ReadyRecord>,
}

/// One drain's plan as the frame's ledger counts it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ProbePlanRun {
    /// What it ran on, and the renderer's drain after it runs on.
    pub(crate) bounds: DrainBounds<ProbeLeft>,
    pub(crate) spend: DrainSpend,
}

/// Reflection-probe residency for one loaded level. Its pools belong to the
/// load `set`: every batch it sends names it, and the renderer refuses a
/// batch for another load's pools. Its reads go through the shared issuer,
/// under a route of its own; dropping the session retires that route.
pub(crate) struct ProbeStreamingSession {
    /// The loaded source this session streams; the route holds its own.
    source: Arc<ReflectionProbeStreamSource>,
    set: LevelSetId,
    controller: ProbeResidencyController,
    targets: Arc<TargetSet>,
    #[cfg(test)]
    ledger: Arc<ProbeRouteLedger>,
    completions: Receiver<ProbeCompletion>,
    /// Registered with the shared issuer on the first drain.
    route: Option<ProbeReadRoute>,
    reads: ProbeReads,
    /// The latest drain's plans, held for the frame's renderer drain. While it
    /// waits no further drain is planned.
    awaiting_renderer: Option<PendingProbeDrain>,
    /// Admitted records wait for a plan that did not run: nothing is offered
    /// until one does.
    parked: bool,
    /// The latest plan, until the frame's renderer drain takes it.
    plan_run: Option<ProbePlanRun>,
    /// Every plan's budgeted steps so far, for the playback row.
    plan_counters: ProbePlanCounters,
    /// What a play drain's plan runs under: the wall clock and the probes'
    /// plan budget, or a test's clock.
    plan_limits: ProbePlanLimits,
    rolled_back_drains: u64,
    consecutive_rolled_back_drains: u32,
    /// An install with no record has been logged: it is taken back on every
    /// drain that meets one, but warns once per session.
    missing_record_warned: bool,
    /// The registered route. Last, so this session's handle on the source
    /// drops first and the source itself drops off the frame thread.
    read_route: Option<ReadRouteHandle>,
}

impl std::fmt::Debug for ProbeStreamingSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProbeStreamingSession")
            .field("set", &self.set)
            .field("read_route", &self.read_route)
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
        set: LevelSetId,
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
            #[cfg(test)]
            ledger,
            completions,
            route: Some(route),
            reads,
            awaiting_renderer: None,
            parked: false,
            plan_run: None,
            plan_counters: ProbePlanCounters::default(),
            plan_limits: probe_plan_limits(),
            rolled_back_drains: 0,
            consecutive_rolled_back_drains: 0,
            missing_record_warned: false,
            read_route: None,
        })
    }

    pub(crate) fn is_for(&self, source: &Arc<ReflectionProbeStreamSource>) -> bool {
        Arc::ptr_eq(&self.source, source)
    }

    /// The streamed source's identity, without keeping it alive.
    pub(crate) fn source_identity(&self) -> Weak<ReflectionProbeStreamSource> {
        Arc::downgrade(&self.source)
    }

    /// Registers this session's route for `load`, if it has none yet.
    pub(crate) fn open_reads(
        &mut self,
        io: &mut StreamIo,
        load: &Arc<StreamLoad>,
    ) -> std::io::Result<()> {
        if self.read_route.is_none() {
            let resource = StreamResource::ReflectionProbe;
            let route = &mut self.route;
            // Tiles are stored raw: this route decodes nothing.
            self.read_route = Some(io.open_route(
                load,
                resource,
                MAX_PROBE_STREAM_PERMITS,
                |_decode| Box::new(route.take().expect("a session opens its reads once")),
            )?);
        }
        Ok(())
    }

    /// First half of this frame's drain: demand from `frame` (the main view's
    /// cells, never the planar mirror's alone), completed reads taken, and
    /// ready records offered to `drain`. `None` without a camera cell: demand
    /// holds. While settling, every drawn probe is demanded as visible.
    pub(crate) fn begin_drain(
        &mut self,
        frame: Option<ProbeDemandFrame<'_>>,
        settling: bool,
        monotonic_seconds: f64,
        drain: &mut LoadOffers<'_>,
    ) -> Result<()> {
        if let Some(frame) = frame {
            self.controller.set_full_demand(settling);
            self.controller
                .update(frame, monotonic_seconds)
                .map_err(probe_error)?;
            self.publish_targets();
        }
        if let Some(route) = &self.read_route {
            route
                .check()
                .map_err(|error| anyhow::anyhow!("[Probe streaming] {error}"))?;
        }
        while let Ok(mut completion) = self.completions.try_recv() {
            // In this session's hand from here.
            completion.held.release();
            self.reads.admit(completion, &self.controller);
        }
        let drain = (!self.parked).then_some(drain);
        self.reads.offer(&self.controller, drain);
        Ok(())
    }

    /// The records earlier plans cut, the admitted records and every pool's
    /// departures become this drain's plans, held for the renderer, within
    /// `bounds`. Each record a plan did not reach stays with its permit,
    /// uncharged, for a later drain; one it did not install otherwise frees
    /// its permit. Its bounds and time wait for [`Self::take_plan_run`].
    pub(crate) fn plan_drain(&mut self, drain: LoadShare<'_>, bounds: DrainBounds<ProbeLeft>) {
        let started = Instant::now();
        let mut budgeted = Duration::ZERO;
        self.parked = false;
        if self.awaiting_renderer.is_none() {
            let mut admitted = self.reads.take_cut();
            admitted.extend(self.reads.take_admitted(drain));
            let mut budget = probe_plan_budget(&self.plan_limits, &bounds);
            let steps = Instant::now();
            let plans = PerClass {
                water: self.plan_class(ReflectionProbeClass::Water, &admitted, &mut budget),
                world: self.plan_class(ReflectionProbeClass::World, &admitted, &mut budget),
            };
            budgeted = steps.elapsed();
            let counters = &mut self.plan_counters;
            counters.steps_ns = counters
                .steps_ns
                .saturating_add(u64::try_from(budgeted.as_nanos()).unwrap_or(u64::MAX));
            for (stops, stopped) in counters.ceiling_stops.iter_mut().zip(budget.at_ceiling()) {
                *stops += u64::from(stopped);
            }
            let taken = admitted.len();
            let (cut, rest): (Vec<_>, Vec<_>) = admitted
                .into_iter()
                .partition(|record| plans[record.class()].cut.contains(&record.probe()));
            let cut_count = cut.len();
            self.plan_counters.cut += cut_count as u64;
            self.reads.keep_cut(cut);
            let mut admitted = rest;
            admitted.retain(|record| plans[record.class()].install.contains(&record.probe()));
            self.reads
                .release_placed(taken - cut_count - admitted.len());
            let work = ReflectionProbeClass::ALL
                .into_iter()
                .any(|class| !plans[class].install.is_empty() || !plans[class].evict.is_empty());
            if work {
                self.awaiting_renderer = Some(PendingProbeDrain {
                    plans,
                    installs: admitted,
                });
            }
        }
        self.plan_run = Some(ProbePlanRun {
            bounds,
            spend: DrainSpend {
                total: started.elapsed(),
                budgeted,
            },
        });
    }

    /// In place of [`Self::plan_drain`] on a frame whose probe drain does not
    /// run: the admitted records keep their permits, charged once, and the
    /// next plan takes them with those earlier plans cut.
    pub(crate) fn park_drain(&mut self, drain: LoadShare<'_>) {
        let admitted = self.reads.take_admitted(drain);
        self.parked |= !admitted.is_empty();
        self.reads.keep_cut(admitted);
    }

    /// Every plan's budgeted steps so far: their time, the probes they cut
    /// and the drains a ceiling stopped each step in.
    pub(crate) fn plan_counters(&self) -> ProbePlanCounters {
        self.plan_counters
    }

    /// This frame's [`Self::plan_drain`], once: nothing until the next one.
    /// The renderer's drain runs later in the frame, on the same bounds, and
    /// the streaming ceiling counts both.
    pub(crate) fn take_plan_run(&mut self) -> ProbePlanRun {
        self.plan_run.take().unwrap_or_default()
    }

    /// Submits the reads the permits allow to the issuer.
    pub(crate) fn request_reads(&mut self) -> Result<()> {
        if let Some(route) = &self.read_route {
            let source = &self.source;
            self.reads
                .request(
                    &self.controller,
                    &|class, tile| source.tile_ranges(class, tile),
                    &mut |request| route.submit(request),
                )
                .map_err(|error| anyhow::anyhow!("[Probe streaming] {error}"))?;
        }
        Ok(())
    }

    fn plan_class(
        &mut self,
        class: ReflectionProbeClass,
        admitted: &[ReadyRecord],
        budget: &mut ProbePlanBudget,
    ) -> ProbeDrainPlan {
        let ready: Vec<u32> = admitted
            .iter()
            .filter(|record| record.class() == class)
            .map(ReadyRecord::probe)
            .collect();
        self.controller.plan_drain_on(class, &ready, budget)
    }

    /// Plans play drains under `limits` from now on: a test's clock.
    #[cfg(test)]
    pub(crate) fn set_plan_limits(&mut self, limits: ProbePlanLimits) {
        self.plan_limits = limits;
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
}

fn probe_error(error: ProbeStreamingError) -> anyhow::Error {
    anyhow::Error::new(error).context("[Probe streaming] demand update")
}
