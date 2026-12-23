//! The level's reflection-probe session on the shared issuer and drain: its
//! drain halves, its renderer drain, and the level's decline.
//! See: context/lib/rendering_pipeline.md §4 (Reflection-probe residency)

use std::sync::Arc;

use anyhow::{Context, Result};
use postretro_level_loader::ReflectionProbeStreamSource;
use postretro_renderer::ReflectionProbeStreamFailed;

use super::sessions::MAX_CONSECUTIVE_ROLLED_BACK_DRAINS;
use super::settle::ResourceSettle;
use super::{LevelReadIssuer, LevelStreaming, StreamingFrame};
use crate::cpu_timing::StreamingStage;
use crate::probe_streaming::controller::ProbeDemandFrame;
use crate::session::probe_residency::{
    ProbeDrainAnswer, ProbeRendererFailure, ProbeStreamingSession,
};

impl LevelStreaming {
    /// The level's probe session; `None` once the level declined it, so a
    /// declined level's probes answer the settle check as not streamed.
    pub(crate) fn probe(&self) -> Option<&ProbeStreamingSession> {
        self.probe.as_ref().filter(|session| !session.is_declined())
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
        self.probe.as_mut().filter(|session| !session.is_declined())
    }

    /// Installs a fresh probe session. Call only after [`Self::retire`].
    pub(crate) fn install_probe(&mut self, session: ProbeStreamingSession) {
        debug_assert!(
            self.probe.is_none() && self.reads.is_none(),
            "a probe session is installed only after retirement"
        );
        self.probe = Some(session);
    }

    /// The probe half of a drain's first step. Returns whether it offered.
    pub(super) fn begin_probe_drain(
        &mut self,
        demand: Option<ProbeDemandFrame<'_>>,
        frame: &StreamingFrame<'_>,
    ) -> Result<bool> {
        if let Some(parked) = self.probe.as_mut().filter(|session| session.is_declined()) {
            parked.drain_declined_completions();
            return Ok(false);
        }
        let Some(probe) = self.probe.as_mut() else {
            return Ok(false);
        };
        probe.begin_drain(
            demand,
            frame.settling,
            frame.monotonic_seconds,
            &mut self.drain,
        )?;
        Ok(true)
    }

    /// The probe half of a drain's second step: its plan, parked for the
    /// frame's renderer drain, on the plan's time budget unless settling,
    /// then the reads the permits allow.
    pub(super) fn finish_probe_drain(&mut self, frame: &StreamingFrame<'_>) -> Result<()> {
        let issuer = self.reads.as_ref().map(LevelReadIssuer::issuer);
        let Some(probe) = self.probe.as_mut().filter(|session| !session.is_declined()) else {
            return Ok(());
        };
        {
            let _scope = frame.cpu.scope(StreamingStage::ProbeDrain);
            probe.plan_drain(&self.drain, frame.settling);
        }
        probe.request_reads(issuer)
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

    /// The level stops streaming its probes; its source is declined, so no
    /// later frame recreates the session. Without a running issuer the
    /// session drops whole; with one, it parks, draining its queue, so the
    /// issuer the other resources read through keeps running. The caller
    /// drops the renderer's batches out.
    pub(crate) fn decline_probe(&mut self) {
        let Some(probe) = self.probe.as_mut() else {
            return;
        };
        self.declined_probe = Some(probe.source_identity());
        if self.reads.is_none() {
            self.probe = None;
        } else {
            probe.park_declined();
        }
    }

    pub(super) fn probe_declined(&self, source: &Arc<ReflectionProbeStreamSource>) -> bool {
        self.declined_probe
            .as_ref()
            .is_some_and(|declined| std::ptr::eq(declined.as_ptr(), Arc::as_ptr(source)))
    }
}
