//! A pool growth on the frame thread: asked by a mandatory install whose
//! room lies only past the pool's size, sized on the stream thread against
//! the held pool, created and zeroed on the upload thread's in-play lane,
//! spread into slices on the write stream, then swapped in. No drain waits
//! on either thread, but capture's synchronous path, which grows whole
//! (`gpu/growth/whole.rs`).
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use std::collections::BTreeSet;
use std::sync::mpsc;

mod lane;
#[cfg(test)]
pub(super) mod ledger;
mod sizing;
mod spread_walk;

pub(super) use lane::{GenerationLane, LaneEvent};
pub(super) use sizing::GrowthSize;
pub(super) use spread_walk::SpreadCursor;

use super::gpu::GrowthPlan;
use super::pool_demand::PoolDemand;
use super::*;
use crate::render::GpuDevice;
use crate::render::uploads::stream_landing::LandingPolicy;

/// The most dense slots one drain's growth slice copies, a node larger
/// than it alone: about 1.5 MiB of atlas texels at the six atlases a level
/// with direct compose holds. Provisional (`streaming-frame-bounds--sh-pool`
/// Task 11), the owner's.
pub(super) const GROWTH_SLICE_SLOTS: u32 = 256;
/// The most sparse row bytes (entries, their offsets and tiles) one drain's
/// slice copies, a row larger than it alone. Provisional (Task 11).
pub(super) const GROWTH_SLICE_ROW_BYTES: u64 = 1 << 20;
/// The most node ordinals and sparse rows one drain's slice walks, live or
/// not: what the frame thread's share of a growth costs, counted in records.
/// Provisional (Task 11).
pub(super) const GROWTH_SLICE_WALK: u32 = 4096;
/// The most bytes one zeroing job on the upload thread writes, a dense layer
/// larger than it alone: the slice bound's GPU work. Provisional (Task 11).
pub(super) const GROWTH_ZERO_BYTES: u64 = 8 << 20;

/// Why a growth's askers are refused, as today's growing drain refuses them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GrowthRefusal {
    DeviceLimit,
    WholeMap(&'static str),
}

/// A growth's frame-thread work, counted in records as each drain sends
/// it: what tests read. The playback row counts a slice's copies where it
/// lands instead (`drain_meter.rs`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct GrowthCounters {
    /// Growths asked, sized, created and swapped.
    pub(super) asked: u64,
    pub(super) swapped: u64,
    /// Slices sent, and the records they named.
    pub(super) slices: u64,
    pub(super) nodes_copied: u64,
    pub(super) slots_copied: u64,
    pub(super) rows_copied: u64,
    /// Node ordinals and rows walked, live or not.
    pub(super) records_walked: u64,
    /// The most records one drain's slice walked.
    pub(super) max_walked_per_drain: u64,
}

/// The one growth open, from its ask to its swap.
struct OpenGrowth {
    /// The clusters that asked for it: the size is dropped when none still
    /// waits on it (P64).
    askers: BTreeSet<u32>,
    /// Every cluster that waits for its swap, the askers included.
    waiters: BTreeSet<u32>,
    phase: Phase,
    /// Drains since the phase began: a model test's fixed count reads it.
    drains: u32,
}

enum Phase {
    /// Asked this drain; the size goes to the stream thread once it returns
    /// (P49).
    Asked {
        demand: PoolDemand,
        mandatory: Vec<u32>,
    },
    /// The stream thread sizes it against the held pool: the sizing hold.
    Sizing {
        reply: mpsc::Receiver<Result<GrowthSize, ShResidencyDrainError>>,
    },
    /// Sized; its generation is asked of the upload thread, once every
    /// family it grows has dropped its retired one (P36).
    Creating { plan: GrowthPlan, requested: bool },
    /// Arrived: every write to a family it grows lands in both, and each
    /// drain's slice copies live records into it.
    Spreading { cursor: SpreadCursor },
    /// Its last slice is out; it swaps in the drain that slice lands.
    Swapping,
}

/// One level's pool growth.
pub(super) struct ShGrowth {
    pub(super) lane: GenerationLane,
    open: Option<OpenGrowth>,
    /// The last slice landed: the swap is this drain's.
    swap_due: bool,
    /// Refusals not yet named in an outcome, by cluster.
    refusals: Vec<(u32, GrowthRefusal)>,
    /// The waiters a swap released, for this drain's outcome.
    released: Vec<u32>,
    /// A swap ran this drain: the growth closes at its end.
    swapped: bool,
    pub(super) counters: GrowthCounters,
    #[cfg(test)]
    pub(super) slice_bound: (u32, u64, u32),
    /// The last size the stream thread returned, and each slice's walk.
    #[cfg(test)]
    pub(super) last_size: Option<GrowthSize>,
    #[cfg(test)]
    pub(super) slice_log: Vec<SliceWalk>,
    /// Sizes made on the frame thread: capture's synchronous growth only.
    #[cfg(test)]
    pub(super) frame_sizings: u64,
}

/// One slice's walk, as a test reads it.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SliceWalk {
    pub(super) walked: u32,
    pub(super) nodes: u32,
    pub(super) slots: u32,
    pub(super) rows: u32,
    pub(super) row_bytes: u64,
    pub(super) last: bool,
}

impl Default for ShGrowth {
    fn default() -> Self {
        Self {
            lane: GenerationLane::new(GROWTH_ZERO_BYTES),
            open: None,
            swap_due: false,
            refusals: Vec::new(),
            released: Vec::new(),
            swapped: false,
            counters: GrowthCounters::default(),
            #[cfg(test)]
            slice_bound: (
                GROWTH_SLICE_SLOTS,
                GROWTH_SLICE_ROW_BYTES,
                GROWTH_SLICE_WALK,
            ),
            #[cfg(test)]
            last_size: None,
            #[cfg(test)]
            slice_log: Vec::new(),
            #[cfg(test)]
            frame_sizings: 0,
        }
    }
}

impl ShGrowth {
    /// The sizing hold: from the ask's drain until the size returns, the
    /// pool holds still. Nothing places, evicts or grows, and no allocator,
    /// node slot or storage reference changes (P22).
    pub(super) fn holds_pool(&self) -> bool {
        matches!(
            self.open.as_ref().map(|open| &open.phase),
            Some(Phase::Asked { .. } | Phase::Sizing { .. })
        )
    }

    /// The cluster waits for the open growth's swap: it rides each hand-off
    /// and places nothing until the drain after the swap (P59).
    pub(super) fn is_waiter(&self, cluster_id: u32) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| open.waiters.contains(&cluster_id))
    }

    /// Whether a generation is spreading or swapping: writes land in both.
    #[cfg(test)]
    pub(super) fn is_spreading(&self) -> bool {
        matches!(
            self.open.as_ref().map(|open| &open.phase),
            Some(Phase::Spreading { .. } | Phase::Swapping)
        )
    }

    /// Whether a generation has been asked of the upload thread and not
    /// handed over.
    #[cfg(test)]
    pub(super) fn is_creating(&self) -> bool {
        matches!(
            self.open.as_ref().map(|open| &open.phase),
            Some(Phase::Creating { .. })
        )
    }

    pub(super) fn take_refusal(&mut self, cluster_id: u32) -> Option<GrowthRefusal> {
        let at = self
            .refusals
            .iter()
            .position(|&(refused, _)| refused == cluster_id)?;
        Some(self.refusals.swap_remove(at).1)
    }

    /// A growth is open, or its swap is due: the drain has growth work.
    pub(super) fn has_work(&self) -> bool {
        self.open.is_some() || self.swap_due || !self.refusals.is_empty() || self.lane.has_out()
    }

    /// The last slice landed.
    pub(super) fn slice_landed(&mut self, last: bool) {
        self.swap_due |= last;
    }
}

impl ShResidencyState {
    /// A capture's synchronous path grows whole in the drain that needs it;
    /// every other landing grows across drains.
    pub(super) fn grows_whole(&self) -> bool {
        self.stream.policy() == LandingPolicy::Synchronous
    }

    /// `cluster_id`, mandatory and its victims spent, has room only past
    /// the pool's size: it asks a growth, or joins the one open. Either way
    /// it waits for the swap (`GrowthWait`). Asking takes the drain's
    /// mandatory set: nothing places after the ask (P49).
    pub(super) fn ask_growth(
        &mut self,
        cluster_id: u32,
        demand: &PoolDemand,
        mandatory: &mut Vec<u32>,
    ) -> ShResidencyDrainError {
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
                });
            }
        }
        ShResidencyDrainError::GrowthWait
    }

    /// At the drain's end: a growth asked in it goes to the stream thread
    /// to be sized, ahead of every queued build. The drain has returned
    /// everything it will place, so the request reaches the stream after it
    /// (P49), and the job's shares of the mirrors freeze them until it
    /// returns.
    pub(super) fn send_growth_sizing(&mut self) {
        let Some(open) = self.growth.open.as_mut() else {
            return;
        };
        if !matches!(open.phase, Phase::Asked { .. }) {
            return;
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
        }));
        let open = self.growth.open.as_mut().expect("checked open");
        open.phase = Phase::Sizing { reply };
        open.drains = 0;
    }

    /// The growth's work at the start of a drain, after the landing: a
    /// swap its last slice made due, a returned size, a generation's
    /// creation or arrival, and the next slice. Counted in records; under a
    /// fixed count only, it may wait for a size or a generation.
    pub(super) fn advance_growth(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        sh: &crate::render::sh_volume::ShVolumeResources,
        selection_weights: &wgpu::Buffer,
        mandatory: &[u32],
    ) -> Result<(), ShResidencyDrainError> {
        if std::mem::take(&mut self.growth.swap_due) {
            self.swap_growth(device, queue, sh, selection_weights)?;
        }
        let policy = self.stream.policy();
        let Some(open) = self.growth.open.as_mut() else {
            // A dropped generation's job may still reply: what it built goes
            // to the lane to drop.
            let _ = self.growth.lane.poll();
            self.meter
                .count_growth_zeroed(self.growth.lane.take_zeroed_bytes());
            return Ok(());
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
        self.advance_generation(device, queue, sh, selection_weights, due)
    }

    /// The size is in: the hold ends. With no asker still waiting on it the
    /// size is dropped (P64); a size past the device limit or the whole map
    /// refuses the askers (P60); otherwise its generation is asked for.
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
        let open = self.growth.open.as_mut().expect("checked open");
        if plan.is_empty() {
            // The pool already holds the size: its waiters place as they ride.
            self.growth.open = None;
            return Ok(());
        }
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

    fn advance_generation(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        sh: &crate::render::sh_volume::ShVolumeResources,
        selection_weights: &wgpu::Buffer,
        due: Option<bool>,
    ) -> Result<(), ShResidencyDrainError> {
        let probe_occlusion_enabled = self.probe_occlusion_enabled();
        let Some(pools) = self.gpu.as_mut() else {
            return Ok(());
        };
        let open = self.growth.open.as_mut().expect("checked open");
        if let Phase::Creating { plan, requested } = &mut open.phase {
            if !*requested {
                // A family's next generation waits for its last one's drop.
                if pools.plan_family_retiring(plan) {
                    return Ok(());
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
                LaneEvent::Abandoned => self.refuse_growth(GrowthRefusal::DeviceLimit),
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

    /// The last slice landed: swap the generation in. Its waiters go back
    /// to the controller, charged from the next drain (P52); none of them
    /// places in this one (P59).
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
        if let Some(pools) = self.gpu.as_mut() {
            pools.swap_in_spread(device, queue, sh, selection_weights)?;
        }
        self.growth.counters.swapped += 1;
        self.meter.count_growth_swap();
        self.growth.swapped = true;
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

    /// At the drain's end: a swapped growth closes, its waiters named for
    /// the controller to charge (P52). The rest of the outcome's growth
    /// facts: the hold, and refusals of clusters the drain did not carry.
    pub(super) fn finish_growth_drain(&mut self, outcome: &mut ShDrainOutcome) {
        if std::mem::take(&mut self.growth.swapped) {
            self.growth.open = None;
        }
        outcome.growth_waiters = std::mem::take(&mut self.growth.released);
        for (cluster_id, refusal) in std::mem::take(&mut self.growth.refusals) {
            match refusal {
                GrowthRefusal::DeviceLimit => outcome.growth_refused.push(cluster_id),
                GrowthRefusal::WholeMap(_) => outcome.growth_whole_map_refused.push(cluster_id),
            }
        }
        outcome.pool_held = self.growth.holds_pool();
    }

    /// A generation reset, unload or level change: the open growth drops
    /// whole, waiting on nothing. A size still out is dropped when it
    /// returns (its receiver goes here); a generation asked for is dropped
    /// on arrival, off the frame thread; a spreading one, and every retired
    /// one, are dropped there too (P24, P35, P54).
    pub(super) fn reset_growth(&mut self) {
        self.growth.open = None;
        self.growth.swap_due = false;
        self.growth.refusals.clear();
        self.growth.released.clear();
        self.growth.swapped = false;
        self.growth.lane.drop_growth();
        if let Some(pools) = self.gpu.as_mut()
            && let Some(spread) = pools.take_spread()
        {
            self.growth.lane.retire(Box::new(spread));
        }
    }

    /// Every retired generation whose work completed goes off the frame
    /// thread to drop.
    pub(super) fn retire_completed_generations(&mut self) {
        let Some(pools) = self.gpu.as_mut() else {
            return;
        };
        for leftovers in pools.take_completed_retirement() {
            self.growth.lane.retire(leftovers);
        }
    }

    pub(in crate::render) fn growth_needs_uploads(&self) -> bool {
        self.growth.lane.needs_uploads()
    }

    /// Build and drop growth generations on the renderer's upload thread.
    pub(in crate::render) fn attach_growth_uploads(
        &mut self,
        uploads: crate::render::UploadSubmitter,
    ) {
        self.growth.lane.attach(uploads);
    }
}

fn sizing_lost() -> ShResidencyDrainError {
    ShResidencyDrainError::StreamFailed("the stream thread dropped a pool growth's sizing".into())
}

impl Drop for ShResidencyState {
    /// The level's state goes with its session: every generation but the
    /// live one, a spreading one and the retired ones, drops off the frame
    /// thread, with the lane (P24, P26, P50).
    fn drop(&mut self) {
        if let Some(pools) = self.gpu.as_mut() {
            for leftovers in pools.take_every_generation_but_live() {
                self.growth.lane.retire(leftovers);
            }
        }
    }
}
