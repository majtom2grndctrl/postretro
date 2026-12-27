//! A growth's steps in the drain: the ask, its size, its generation's
//! arrival, its swap, and what the drain's outcome says of it.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use std::collections::BTreeSet;
use std::sync::mpsc;

use super::super::gpu::GrowthPlan;
use super::super::pool_demand::PoolDemand;
use super::super::*;
use super::phase::{OpenGrowth, Phase};
use super::resize::{ShPoolResizeEnd, ShPoolStepKind, ShPoolStepStage, warn_of_growth};
use super::retirement::PendingRetirement;
use super::{GrowthRefusal, GrowthSize, LaneEvent, SpreadCursor};
use crate::render::GpuDevice;
use crate::render::uploads::stream_landing::LandingPolicy;

impl ShResidencyState {
    /// A capture's synchronous path grows whole in the drain that needs it;
    /// every other landing grows across drains.
    pub(in crate::render::sh_streaming) fn grows_whole(&self) -> bool {
        self.stream.policy() == LandingPolicy::Synchronous
    }

    /// `cluster_id`, mandatory and its victims spent, has room only past
    /// the pool's size: it asks a growth, or joins the one open. Either way
    /// it waits for the swap (`GrowthWait`). Asking takes the drain's
    /// mandatory set: nothing places after the ask.
    ///
    /// No ask is made in a swap's drain, nor while any of the swap's
    /// waiters, still a mandatory target, has yet to try: the new growth's
    /// sizing hold would keep it out of the hand-off. The asker waits,
    /// blocked and holding nothing, and asks again next drain, ahead of any
    /// planned resize.
    ///
    /// A planned resize under way finishes first: the asker waits for its
    /// swap, and asks then if it still finds no room.
    pub(in crate::render::sh_streaming) fn ask_growth(
        &mut self,
        cluster_id: u32,
        demand: &PoolDemand,
        mandatory: &mut Vec<u32>,
    ) -> ShResidencyDrainError {
        if self.growth.swapped || !self.growth.charged.is_empty() {
            self.growth.ask_deferred = true;
            self.growth.resize.need_deferred = true;
            return ShResidencyDrainError::GrowthWait;
        }
        match self.growth.open.as_mut() {
            Some(open) => {
                open.waiters.insert(cluster_id);
            }
            None => {
                self.growth.counters.asked += 1;
                self.meter.count_growth_ask();
                self.growth.open = Some(OpenGrowth {
                    askers: BTreeSet::from([cluster_id]),
                    waiters: BTreeSet::from([cluster_id]),
                    phase: Phase::Asked {
                        demand: demand.clone(),
                        mandatory: std::mem::take(mandatory),
                    },
                    drains: 0,
                    planned: None,
                    bytes: None,
                });
            }
        }
        ShResidencyDrainError::GrowthWait
    }

    /// At the drain's end: a growth asked in it goes to the stream thread
    /// to be sized, ahead of every queued build. The drain has returned
    /// everything it will place, so the request reaches the stream after
    /// it, and the job's shares of the mirrors freeze them until it returns.
    pub(in crate::render::sh_streaming) fn send_growth_sizing(
        &mut self,
    ) -> Result<(), ShResidencyDrainError> {
        let Some(open) = self.growth.open.as_mut() else {
            return Ok(());
        };
        if !matches!(open.phase, Phase::Asked { .. }) {
            return Ok(());
        }
        let Phase::Asked { demand, mandatory } = std::mem::replace(
            &mut open.phase,
            Phase::Creating {
                plan: GrowthPlan::default(),
                requested: false,
            },
        ) else {
            unreachable!("checked asked");
        };
        let job = self.sizing_job(demand, mandatory);
        let (sender, reply) = mpsc::channel();
        self.stream.run_ahead(Box::new(move || {
            // The job's shares drop with it, here, before the size is sent.
            let size = job.size();
            let _ = sender.send(size);
        }))?;
        let open = self.growth.open.as_mut().expect("checked open");
        open.phase = Phase::Sizing { reply };
        open.drains = 0;
        Ok(())
    }

    /// The growth's work at the start of a drain, after the landing: a
    /// retirement fence whose requests have landed, the waiters pruned to
    /// the mandatory targets, a swap its last slice made due, a returned
    /// size, a generation's creation or arrival, and the next slice.
    /// Counted in records; under a fixed count only, it may wait for a size
    /// or a generation.
    pub(in crate::render::sh_streaming) fn advance_growth(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        sh: &crate::render::sh_volume::ShVolumeResources,
        selection_weights: &wgpu::Buffer,
        mandatory: &[u32],
    ) -> Result<(), ShResidencyDrainError> {
        self.growth.prune_waiters(&self.targets, mandatory);
        self.advance_swap(device, queue, sh, selection_weights)?;
        let policy = self.stream.policy();
        let Some(open) = self.growth.open.as_mut() else {
            // A dropped generation's job may still reply: what it built goes
            // to the lane to drop.
            let _ = self.growth.lane.poll();
            self.meter
                .count_growth_zeroed(self.growth.lane.take_zeroed_bytes());
            return self.begin_asked_resize();
        };
        open.drains += 1;
        let due = match policy {
            LandingPolicy::FixedCount(count) => Some(open.drains >= count.max(1)),
            _ => None,
        };
        if let Phase::Sizing { reply } = &open.phase {
            let size = match due {
                // A model test's fixed count: the size returns in its drain.
                Some(true) => Some(reply.recv().map_err(|_| sizing_lost())),
                Some(false) => None,
                None => match reply.try_recv() {
                    Ok(size) => Some(Ok(size)),
                    Err(mpsc::TryRecvError::Empty) => None,
                    Err(mpsc::TryRecvError::Disconnected) => Some(Err(sizing_lost())),
                },
            };
            if let Some(size) = size {
                // The hold ends in this drain, whatever the size says.
                let size = size??;
                #[cfg(test)]
                {
                    self.growth.last_size = Some(size.clone());
                }
                self.size_returned(size, mandatory)?;
            }
            return Ok(());
        }
        if self.give_way_to_need() {
            return Ok(());
        }
        self.advance_generation(device, queue, sh, selection_weights, due)
    }

    /// What the landing made due of a size change: a retirement's fence, the
    /// end of a retired step, and the swap.
    pub(super) fn advance_swap(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        sh: &crate::render::sh_volume::ShVolumeResources,
        selection_weights: &wgpu::Buffer,
    ) -> Result<(), ShResidencyDrainError> {
        self.arm_landed_retirement(queue);
        self.note_retired_step();
        if std::mem::take(&mut self.growth.swap_due) {
            self.swap_growth(device, queue, sh, selection_weights)?;
        }
        Ok(())
    }

    /// The size is in: the hold ends. With no asker still waiting on it the
    /// size is dropped; a size past the device limit or the whole map
    /// refuses the askers; otherwise its generation is asked for.
    fn size_returned(
        &mut self,
        size: GrowthSize,
        mandatory: &[u32],
    ) -> Result<(), ShResidencyDrainError> {
        let targets = &self.targets;
        let open = self
            .growth
            .open
            .as_mut()
            .expect("a size returns to its growth");
        open.askers.retain(|cluster_id| {
            targets.contains(cluster_id) && mandatory.binary_search(cluster_id).is_ok()
        });
        if open.askers.is_empty() {
            // Nothing created from it; the waiters ask again as they fail.
            self.growth.open = None;
            return Ok(());
        }
        let Some(pools) = self.gpu.as_ref() else {
            self.growth.open = None;
            return Ok(());
        };
        let plan = match pools.growth_plan(&size.needed, &size.wanted, &self.source_metadata) {
            Ok(plan) => plan,
            Err(ShResidencyDrainError::GpuDeviceLimit { .. }) => {
                self.refuse_growth(GrowthRefusal::DeviceLimit);
                return Ok(());
            }
            Err(ShResidencyDrainError::PoolAtWholeMap { family }) => {
                self.refuse_growth(GrowthRefusal::WholeMap(family));
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        if plan.is_empty() {
            // The pool already holds the size: its waiters place as they ride.
            self.growth.open = None;
            return Ok(());
        }
        let bytes = self.step_bytes(ShPoolStepKind::Need, &plan)?;
        let open = self.growth.open.as_mut().expect("checked open");
        open.bytes = Some(bytes);
        open.phase = Phase::Creating {
            plan,
            requested: false,
        };
        open.drains = 0;
        Ok(())
    }

    /// End the open growth, refusing its waiters as today's growing drain
    /// refuses them; with no generation made of it.
    fn refuse_growth(&mut self, refusal: GrowthRefusal) {
        let Some(open) = self.growth.open.take() else {
            return;
        };
        if let GrowthRefusal::WholeMap(family) = refusal
            && let Some(&first) = open.askers.first()
        {
            self.warn_whole_map_refusal(family, first);
        }
        self.growth.refusals.extend(
            open.waiters
                .into_iter()
                .filter(|cluster_id| self.targets.contains(cluster_id))
                .map(|cluster_id| (cluster_id, refusal)),
        );
    }

    pub(super) fn advance_generation(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        sh: &crate::render::sh_volume::ShVolumeResources,
        selection_weights: &wgpu::Buffer,
        due: Option<bool>,
    ) -> Result<(), ShResidencyDrainError> {
        let probe_occlusion_enabled = self.probe_occlusion_enabled();
        let permitted = self.may_create_generation();
        let Some(pools) = self.gpu.as_mut() else {
            return Ok(());
        };
        let open = self.growth.open.as_mut().expect("checked open");
        let needed = open.planned.is_none();
        if let Phase::Creating { plan, requested } = &mut open.phase {
            if !*requested {
                // A family's next generation waits for its last one's drop,
                // and any for the caller's word: nothing exists of it yet.
                if !permitted || pools.plan_family_retiring(plan) {
                    return Ok(());
                }
                if needed {
                    warn_of_growth(pools, plan, self.growth.resize.expected.as_ref());
                }
                let spec = pools.generation_spec(
                    plan,
                    &self.base_metadata,
                    probe_occlusion_enabled,
                    sh.depth_tiles.grid_words(),
                );
                let claim = pools.generation_claim();
                self.growth.lane.request(spec, claim, device, queue.raw());
                *requested = true;
            }
            let event = match due {
                Some(false) => return Ok(()),
                Some(true) => self.growth.lane.settle(),
                None => self.growth.lane.poll(),
            };
            self.meter
                .count_growth_zeroed(self.growth.lane.take_zeroed_bytes());
            match event {
                LaneEvent::Pending | LaneEvent::Idle => {}
                LaneEvent::Abandoned if needed => self.refuse_growth(GrowthRefusal::DeviceLimit),
                LaneEvent::Abandoned => self.stop_planned_resize(Some(ShPoolResizeEnd::Abandoned)),
                LaneEvent::Arrived(generation) => {
                    let cursor = SpreadCursor::new(&generation);
                    pools.arrive(*generation, device, sh, selection_weights)?;
                    let open = self.growth.open.as_mut().expect("checked open");
                    open.phase = Phase::Spreading { cursor };
                    open.drains = 0;
                    // The first slice goes in the arrival's drain.
                    self.send_growth_slice(device, queue)?;
                }
            }
            return Ok(());
        }
        if matches!(open.phase, Phase::Spreading { .. }) {
            self.send_growth_slice(device, queue)?;
        }
        Ok(())
    }

    /// The last slice landed: swap the generation in. Requests sent before
    /// the swap named the displaced generation, so its fence is armed once
    /// the last of them lands: here when none is out, else in the drain
    /// that lands it. The waiters still mandatory targets go back to the
    /// controller, charged from the next drain; none of them places in this
    /// one.
    fn swap_growth(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        sh: &crate::render::sh_volume::ShVolumeResources,
        selection_weights: &wgpu::Buffer,
    ) -> Result<(), ShResidencyDrainError> {
        let Some(open) = self.growth.open.as_mut() else {
            return Ok(());
        };
        debug_assert!(matches!(open.phase, Phase::Swapping));
        if let Some(pools) = self.gpu.as_mut()
            && let Some(complete) = pools.swap_in_spread(device, sh, selection_weights)?
        {
            self.growth.retirements.push(PendingRetirement {
                through: self.stream.requested(),
                complete,
            });
            self.arm_landed_retirement(queue);
        }
        let open = self.growth.open.as_mut().expect("checked open");
        let kind = open.kind();
        self.growth.resize.retiring = open
            .bytes
            .map(|bytes| bytes.at(kind, ShPoolStepStage::Retiring));
        if kind == ShPoolStepKind::Need {
            self.growth.counters.swapped += 1;
            self.meter.count_growth_swap();
            self.note_need_growth();
        }
        self.growth.swapped = true;
        let open = self.growth.open.as_mut().expect("checked open");
        // Keep the waiters this drain, so none places in it; the outcome
        // names those still targeted.
        open.phase = Phase::Swapping;
        let waiters: Vec<u32> = open
            .waiters
            .iter()
            .copied()
            .filter(|cluster_id| self.targets.contains(cluster_id))
            .collect();
        self.growth.released = waiters;
        Ok(())
    }

    /// A growth that swapped in closes, its waiters charged.
    pub(super) fn close_swapped_growth(&mut self) {
        if std::mem::take(&mut self.growth.swapped) {
            self.growth.open = None;
            self.growth
                .charged
                .extend(self.growth.released.iter().copied());
        }
    }

    /// At the drain's end: a swapped growth closes, its waiters named for
    /// the controller to charge and kept charged until each tries. The rest
    /// of the outcome's growth facts: the hold, and refusals of clusters
    /// the drain did not carry.
    pub(in crate::render::sh_streaming) fn finish_growth_drain(
        &mut self,
        outcome: &mut ShDrainOutcome,
    ) {
        self.close_swapped_growth();
        // One a step outside a drain swapped in may have placed since.
        let growth = &mut self.growth;
        growth.released.retain(|id| growth.charged.contains(id));
        outcome.growth_waiters = std::mem::take(&mut growth.released);
        for (cluster_id, refusal) in std::mem::take(&mut self.growth.refusals) {
            match refusal {
                GrowthRefusal::DeviceLimit => outcome.growth_refused.push(cluster_id),
                GrowthRefusal::WholeMap(_) => outcome.growth_whole_map_refused.push(cluster_id),
            }
        }
        outcome.pool_held = self.growth.holds_pool();
        outcome.victims_wanted = self.growth.wants_victims();
    }
}

fn sizing_lost() -> ShResidencyDrainError {
    ShResidencyDrainError::StreamFailed("the stream thread dropped a pool growth's sizing".into())
}
