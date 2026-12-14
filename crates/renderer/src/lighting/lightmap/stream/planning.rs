// Repack chains between a level's drains and its planning worker, and growth between them and the upload thread: the request after a submit, the result offered as the landing policy allows, and the wait only the synchronous preload and harnesses make.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use postretro_render_cpu::lightmap_pool::{PlanCounts, PlannedChain, PoolKind};

use super::LightmapStreamState;
use crate::render::{GpuDevice, UploadSubmitter};

/// Drains a level hold may run, from its request to its last slice, before
/// it is reported: 24 frames, 0.4 s at 60 Hz, at production's one drain a
/// frame. A hold past it is logged and counted once, never cut short.
pub(crate) const HOLD_CEILING_DRAINS: u64 = 24;

/// When a chain the worker returned lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlanLanding {
    /// Production: in the first drain after the result is in. No drain
    /// waits for it.
    FirstReady,
    /// Harnesses and tests: no earlier than this many drains after the one
    /// that asked, so repeated runs land alike. A result not in by then
    /// lands in the first drain after it is, and counts as an overrun.
    /// Production builds construct none; the CPU walk harness lands its
    /// own chains the same way (`PoolMirror`).
    #[cfg_attr(not(test), allow(dead_code))]
    AfterDrains(u64),
}

impl LightmapStreamState {
    /// Choose when chains land.
    #[cfg(test)]
    pub(crate) fn set_plan_landing(&mut self, landing: PlanLanding) {
        self.landing = landing;
    }

    /// Before a drain plans: take what the worker returned and offer the
    /// request's chain if the landing policy allows it this drain. Never
    /// waits.
    pub(super) fn offer_plan_results(&mut self) {
        while let Some(chain) = self.planner.try_result() {
            self.receive_chain(chain);
        }
        let Some(chain) = self.waiting_chain.take() else {
            return;
        };
        let landing_drain = self.drains_since_request() + 1;
        if let PlanLanding::AfterDrains(count) = self.landing
            && landing_drain < count
        {
            self.waiting_chain = Some(chain);
            return;
        }
        if let Err(stale) = self.model.offer_plan(chain) {
            self.planner.retire(vec![stale]);
        }
    }

    /// Keep the result of the request out; anything else is stale, and
    /// drops on the worker.
    fn receive_chain(&mut self, chain: PlannedChain) {
        if self.model.plan_out_id() == Some(chain.id()) {
            self.waiting_chain = Some(chain);
        } else {
            self.planner.retire(vec![chain.retire()]);
        }
    }

    fn drains_since_request(&self) -> u64 {
        self.counters.drains - self.plan_requested_at
    }

    /// After the drain submitted: send its request, if it built one, drop
    /// what the model let go of off the frame thread, and count the chains.
    pub(super) fn hand_out_plan(&mut self, before: PlanCounts) {
        if let Some(request) = self.model.take_plan_request() {
            self.planner.request(request);
            self.plan_requested_at = self.counters.drains;
        }
        self.planner.retire(self.model.take_retired_plan_state());
        self.note_hold_length();
        let after = self.model.plan_counts();
        let c = &mut self.counters;
        c.plans_requested = after.requested;
        c.plans_dropped = after.dropped;
        c.plan_in_flight_drains += u64::from(self.model.plan_out());
        if after.landed > before.landed {
            c.plans_landed = after.landed;
            let drains = c.drains - self.plan_requested_at;
            c.last_plan_drains = drains;
            if let PlanLanding::AfterDrains(count) = self.landing
                && drains > count
            {
                c.plan_overruns += 1;
                log::warn!(
                    "[Renderer] A lightmap repack plan landed {drains} drains after its \
                     request, past the fixed {count}"
                );
            }
        }
    }

    /// Count a hold that has just run past the ceiling.
    fn note_hold_length(&mut self) {
        let drains = self.counters.drains;
        if !self.model.level_held() {
            self.hold_began_at = None;
            return;
        }
        let began = *self.hold_began_at.get_or_insert(drains);
        if drains - began == HOLD_CEILING_DRAINS {
            self.counters.long_holds += 1;
            log::warn!(
                "[Renderer] A lightmap pool hold ran past its ceiling of {HOLD_CEILING_DRAINS} \
                 drains; it goes on until its last slice lands"
            );
        }
    }

    /// Wait for the worker's result for the request out, and for every
    /// growth job out on the upload thread: only the synchronous preload and
    /// test harnesses call this. Returns whether anything came in; the
    /// landing policy still decides the drain a chain lands, and the next
    /// drain offers a finished generation.
    pub(crate) fn settle_plan(&mut self) -> bool {
        let growth_reported = self.growth.settle(&mut self.counters);
        while self.waiting_chain.is_none() && self.model.plan_awaited() {
            let Some(chain) = self.planner.wait_result() else {
                return growth_reported;
            };
            self.receive_chain(chain);
        }
        self.waiting_chain.is_some() || growth_reported
    }

    /// After the drain submitted: drop each generation a reset let go of
    /// before its swap, and ask the upload thread for each one the drain
    /// asked for. Growth runs on a frame with no scope open: its jobs read in
    /// the stream's family and lifetime.
    pub(super) fn hand_out_growth(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
    ) {
        let _claim = postretro_memory::scope_claim(self.table.claim());
        for kind in PoolKind::ALL {
            let pool = &self.model.plan().pools[kind];
            let (dropped, request) = (pool.growth_dropped, pool.growth_request);
            if dropped {
                self.growth.drop_growth(kind, &mut self.counters);
            }
            if let Some(growth) = request {
                self.growth
                    .request(kind, growth, self.format, device, queue.raw());
            }
        }
    }

    /// Whether growth has no upload thread to build on yet.
    pub(crate) fn needs_uploads(&self) -> bool {
        self.growth.needs_uploads()
    }

    /// Build growth on the renderer's upload thread, its in-play lane.
    pub(crate) fn attach_uploads(&mut self, uploads: UploadSubmitter) {
        self.growth.attach(uploads);
    }

    /// Whether a chain is out, offered, or waiting to land.
    #[cfg(test)]
    pub(crate) fn plan_out(&self) -> bool {
        self.model.plan_out()
    }
}
