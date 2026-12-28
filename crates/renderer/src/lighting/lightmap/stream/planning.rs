// Repack chains between a level's drains and its planning worker, and growth between them and the upload thread: the request once nothing can fail its drain, the result offered as the landing policy allows, and the wait only the synchronous preload and harnesses make.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use postretro_render_cpu::lightmap_pool::{PerPool, PlanCounts, PlannedChain, PoolKind};

use super::growth::{NextSize, SizeChange};
use super::plan_worker::WorkerGone;
use super::{LightmapDrainWork, LightmapStreamState};
use crate::render::{GpuDevice, UploadSubmitter};

/// When a chain the worker returned lands under test. Production lands it
/// in the first drain after the result is in, and no drain waits for it;
/// the CPU walk harness lands its own chains at a fixed count
/// (`PoolMirror`).
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlanLanding {
    /// As production does.
    FirstReady,
    /// No earlier than this many drains after the one that asked, so
    /// repeated runs land alike. A result not in by then lands in the first
    /// drain after it is, and counts as an overrun.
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
    /// waits. A worker that is gone drops the chain out, and the level plans
    /// in the drain from then on.
    pub(super) fn offer_plan_results(&mut self) {
        self.retire_stale_chain();
        loop {
            match self.planner.try_result() {
                Ok(Some(chain)) => self.receive_chain(chain),
                Ok(None) => break,
                Err(WorkerGone) => {
                    self.lose_planner();
                    break;
                }
            }
        }
        let Some(chain) = self.waiting_chain.take() else {
            return;
        };
        if self.landing_due_later() {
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
        self.retire_stale_chain();
        if self.model.plan_out_id() == Some(chain.id()) {
            self.waiting_chain = Some(chain);
        } else {
            self.planner.retire(vec![chain.retire()]);
        }
    }

    /// A held result a reset dropped the request of drops on the worker,
    /// before a newer result takes its place or a wait reads it as in.
    fn retire_stale_chain(&mut self) {
        let current = self.model.plan_out_id();
        if let Some(chain) = self
            .waiting_chain
            .take_if(|chain| Some(chain.id()) != current)
        {
            self.planner.retire(vec![chain.retire()]);
        }
    }

    /// The planning worker is gone: it panicked, so no result will come.
    /// Logged once; the model drops the chain out and plans in the drain for
    /// the rest of the level, which degrades the level without holding it.
    fn lose_planner(&mut self) {
        if std::mem::replace(&mut self.planner_lost, true) {
            return;
        }
        log::error!(
            "[Renderer] Streamed lightmap: the planning worker is gone; the chain out is dropped, \
             and this level plans its repacks in the drain from now on"
        );
        // Nothing is left to drop it on: it drops here.
        drop(self.waiting_chain.take());
        self.model.lose_plan_worker();
    }

    /// Whether the landing policy holds a result in hand back this drain.
    #[cfg(test)]
    fn landing_due_later(&self) -> bool {
        let landing_drain = self.drains_since_request() + 1;
        matches!(self.landing, PlanLanding::AfterDrains(count) if landing_drain < count)
    }

    #[cfg(not(test))]
    fn landing_due_later(&self) -> bool {
        false
    }

    fn drains_since_request(&self) -> u64 {
        self.counters.drains - self.plan_requested_at
    }

    /// Once nothing can fail the drain: send its request, if it built one,
    /// drop what the model let go of off the frame thread, and count the
    /// chains.
    pub(super) fn hand_out_plan(&mut self, before: PlanCounts) {
        if let Some(request) = self.model.take_plan_request() {
            self.planner.request(request);
            self.plan_requested_at = self.counters.drains;
        }
        self.planner.retire(self.model.take_retired_plan_state());
        let after = self.model.plan_counts();
        let since_request = self.drains_since_request();
        let c = &mut self.counters;
        c.plans_requested = after.requested;
        c.plans_dropped = after.dropped;
        c.plan_in_flight_drains += u64::from(self.model.plan_out());
        if after.landed > before.landed {
            c.plans_landed = after.landed;
            c.last_plan_drains = since_request;
            self.count_overrun();
        }
    }

    /// A harness's chain that landed past its fixed count.
    #[cfg(test)]
    fn count_overrun(&mut self) {
        let drains = self.counters.last_plan_drains;
        if let PlanLanding::AfterDrains(count) = self.landing
            && drains > count
        {
            self.counters.plan_overruns += 1;
            log::warn!(
                "[Renderer] A lightmap repack plan landed {drains} drains after its request, \
                 past the fixed {count}"
            );
        }
    }

    #[cfg(not(test))]
    fn count_overrun(&mut self) {}

    /// Wait for the worker's result for the request out, and for every
    /// growth job out on the upload thread: only the synchronous preload and
    /// test harnesses call this. Returns whether anything came in; the
    /// landing policy still decides the drain a chain lands, and the next
    /// drain offers a finished generation.
    pub(crate) fn settle_plan(&mut self) -> bool {
        let growth_reported = self.growth.settle(&mut self.counters);
        self.retire_stale_chain();
        while self.waiting_chain.is_none() && self.model.plan_awaited() {
            let Some(chain) = self.planner.wait_result() else {
                return growth_reported;
            };
            self.receive_chain(chain);
        }
        self.waiting_chain.is_some() || growth_reported
    }

    /// Once nothing can fail the drain: drop each generation the model let go
    /// of before its swap, and ask the upload thread for each one the drain
    /// asked for, a shrink's block table with it. Each request carries the
    /// stream's memory claim, which its jobs read in, retries included.
    pub(super) fn hand_out_growth(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
    ) {
        for kind in PoolKind::ALL {
            let pool = &self.model.plan().pools[kind];
            let dropped = pool.growth_dropped || pool.shrink_dropped;
            let grows = pool.growth_request.map(SizeChange::Grow);
            let change = grows.or(pool.shrink_request.map(SizeChange::Shrink));
            if dropped {
                self.stream.drop_growth(kind);
                self.growth.drop_growth(kind, &mut self.counters);
            }
            if let Some(change) = change {
                let shrinks = matches!(change, SizeChange::Shrink(_));
                self.growth.request(
                    kind,
                    NextSize {
                        change,
                        format: self.format,
                        blank_table: shrinks.then(|| self.blank_table.clone()),
                    },
                    self.table.claim(),
                    device,
                    queue.raw(),
                );
            }
        }
    }

    /// The drain planned and asked: what counts against the frame.
    pub(super) fn note_drain_work(&mut self) {
        let plan = self.model.plan();
        let growth = &self.growth;
        self.drain_work = LightmapDrainWork {
            landed: self.drain_work.landed,
            budgeted: self.model.budgeted_time(),
            // A shrink's copies cost what a repack's do, and share their count.
            repack_copies: PoolKind::ALL
                .into_iter()
                .map(|kind| {
                    let pool = &plan.pools[kind];
                    let shrink = pool.shrink_slice.as_ref();
                    pool.copies.len() + shrink.map_or(0, |slice| slice.copies.len())
                })
                .sum(),
            growth_layers: PerPool::from_fn(|kind| {
                let copied = plan.pools[kind].growth_slice.map_or(0, |slice| slice.count);
                copied + growth.layers_asked(kind)
            }),
        };
    }

    /// What the last drain landed and asked of the GPU.
    pub(crate) fn drain_work(&self) -> LightmapDrainWork {
        self.drain_work
    }

    /// Whether growth has no upload thread to build on yet.
    pub(crate) fn needs_uploads(&self) -> bool {
        self.growth.needs_uploads()
    }

    /// Build growth on the renderer's upload thread, its in-play lane.
    pub(crate) fn attach_uploads(&mut self, uploads: UploadSubmitter) {
        self.growth.attach(uploads);
    }

    /// The level is left for good: no growth still queued is built.
    pub(crate) fn leave_growths(&self) {
        self.growth.leave();
    }

    /// Whether a chain is out, offered, or waiting to land.
    #[cfg(test)]
    pub(crate) fn plan_out(&self) -> bool {
        self.model.plan_out()
    }
}
