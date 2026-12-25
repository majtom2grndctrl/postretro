//! The level's reflection-probe session on the shared issuer and drain: its
//! drain halves, its renderer drain, and the level's decline.
//! See: context/lib/rendering_pipeline.md §4 (Reflection-probe residency)

use std::sync::Arc;

use anyhow::{Context, Result};
use postretro_level_loader::{DrainBounds, ProbeLeft, ReflectionProbeStreamSource};
use postretro_renderer::ReflectionProbeStreamFailed;
use postretro_stage_timing::StageFrame;

use super::LevelStreaming;
use super::sessions::MAX_CONSECUTIVE_ROLLED_BACK_DRAINS;
use super::settle::ResourceSettle;
use crate::cpu_timing::StreamingStage;
use crate::probe_streaming::controller::ProbeDemandFrame;
use crate::session::probe_residency::{
    ProbeDrainAnswer, ProbeRendererFailure, ProbeStreamingSession,
};
use crate::streaming::shared_drain::{LoadOffers, LoadShare};

impl LevelStreaming {
    /// The level's probe session; `None` once the level declined it, so a
    /// declined level's probes answer the settle check as not streamed.
    pub(crate) fn probe(&self) -> Option<&ProbeStreamingSession> {
        self.probe.as_ref()
    }

    /// The probes' settle answer: the presented pose's mandatory probes and
    /// every probe it draws, world probes past the reflection distance never
    /// among them, landed in their pools: one planned, its batch still out,
    /// keeps the answer unsettled. A probe its pool refuses for
    /// capacity counts as settled and reveals unbound. All-resident, or
    /// declined, answers not streamed.
    pub(crate) fn probe_settle(&self) -> ResourceSettle {
        ResourceSettle::of(self.probe().map(|probe| probe.controller().unsettled()))
    }

    /// The probes' settle set in probe-class units (a probe binding water
    /// and world faces counts once per pool); `None` when probes do not
    /// stream or have not derived demand yet.
    pub(crate) fn probe_settle_set_size(&self) -> Option<usize> {
        self.probe()
            .and_then(|probe| probe.controller().settle_set_size())
    }

    /// The probe plans' budgeted steps so far; `None` when probes do not
    /// stream.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub(crate) fn probe_plan_counters(
        &self,
    ) -> Option<crate::probe_streaming::plan_budget::ProbePlanCounters> {
        self.probe().map(ProbeStreamingSession::plan_counters)
    }

    pub(crate) fn probe_mut(&mut self) -> Option<&mut ProbeStreamingSession> {
        self.probe.as_mut()
    }

    /// The probe half of a drain's first step. Returns whether it offered.
    pub(super) fn begin_probe_drain(
        &mut self,
        demand: Option<ProbeDemandFrame<'_>>,
        settling: bool,
        monotonic_seconds: f64,
        offers: &mut LoadOffers<'_>,
    ) -> Result<bool> {
        let Some(probe) = self.probe.as_mut() else {
            return Ok(false);
        };
        probe.begin_drain(demand, settling, monotonic_seconds, offers)?;
        Ok(true)
    }

    /// The probe half of a drain's second step: its plan, within `bounds`, for
    /// the frame's renderer drain, then the reads the permits allow. Without
    /// bounds the drain does not run: what was admitted waits, and the reads
    /// go on.
    pub(super) fn finish_probe_drain(
        &mut self,
        bounds: Option<DrainBounds<ProbeLeft>>,
        cpu: &StageFrame<StreamingStage>,
        share: LoadShare<'_>,
    ) -> Result<()> {
        let Some(probe) = self.probe.as_mut() else {
            return Ok(());
        };
        {
            let _scope = cpu.scope(StreamingStage::ProbeDrain);
            match bounds {
                Some(bounds) => probe.plan_drain(share, bounds),
                None => probe.park_drain(share),
            }
        }
        probe.request_reads()
    }

    /// Applies the renderer's answer to the probe session's drain. A refused
    /// batch is rolled back; one that recurs on
    /// [`MAX_CONSECUTIVE_ROLLED_BACK_DRAINS`] drains in a row, or a renderer
    /// holding no streamed pool, declines probe streaming for the level:
    /// landed probes keep drawing, the rest draw unbound. A failed probe
    /// stream is the only error, and fatal.
    pub(crate) fn apply_probe_drain(
        &mut self,
        result: Result<ProbeDrainAnswer, ReflectionProbeStreamFailed>,
    ) -> Result<()> {
        let answer = result.context("[Probe streaming] renderer drain")?;
        let Some(Err((failure, error))) = answer else {
            return Ok(());
        };
        let Some(probe) = self.probe_mut() else {
            return Ok(());
        };
        match failure {
            ProbeRendererFailure::NotStreaming => {
                log::warn!(
                    "[Probe streaming] the renderer holds no streamed probe pools ({error}); \
                     probe streaming stops for this level"
                );
                self.decline_probe();
            }
            ProbeRendererFailure::SetGone => {}
            ProbeRendererFailure::RolledBack => {
                if probe.consecutive_rolled_back_drains() >= MAX_CONSECUTIVE_ROLLED_BACK_DRAINS {
                    log::error!(
                        "[Probe streaming] {MAX_CONSECUTIVE_ROLLED_BACK_DRAINS} renderer drains \
                         in a row were refused and rolled back (last: {error}); probe streaming \
                         stops for this level, and probes not yet landed draw unbound"
                    );
                    self.decline_probe();
                }
            }
        }
        Ok(())
    }

    /// The level stops streaming its probes: the session and its reads go,
    /// and its source is declined, so no later frame recreates it. Probes
    /// already landed keep their whole records and draw. The caller drops
    /// the renderer's batches out.
    pub(crate) fn decline_probe(&mut self) {
        if let Some(probe) = self.probe.take() {
            self.declined_probe = Some(probe.source_identity());
        }
    }

    pub(super) fn probe_declined(&self, source: &Arc<ReflectionProbeStreamSource>) -> bool {
        self.declined_probe
            .as_ref()
            .is_some_and(|declined| std::ptr::eq(declined.as_ptr(), Arc::as_ptr(source)))
    }
}
