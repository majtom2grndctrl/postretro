//! A size change of a level beside the running one that the running level's
//! mandatory work waits on: it moves on where the frame left that level's
//! drain no room.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool; Seam windows)

use std::time::Duration;

use postretro_level_loader::ShLeft;

use super::super::drain_limits::{DrainBudget, DrainLimits};
use super::super::pool_admission::Departures;
use super::super::*;
use super::phase::Phase;
use crate::render::GpuDevice;
use crate::render::uploads::SliceBound;
use crate::render::uploads::stream_landing::{LandedSlices, LandingBound};

impl ShResidencyState {
    /// Whether the running level's mandatory work waits on this level's open
    /// size change, until said otherwise. Say it again once the change has
    /// asked for more: only what is out by now is raised.
    pub(in crate::render) fn await_resize(&mut self, awaited: bool) {
        self.growth.resize.awaited = awaited;
        self.stream
            .raise_step(awaited, self.growth.waits_on_request());
    }

    /// Whether the last drain asked for a zeroing job.
    pub(in crate::render) fn growth_asked_zeroing(&self) -> bool {
        self.growth.lane.zeroing_asked()
    }

    /// The open size change's share of a frame that ran no drain here: land
    /// one slice, then swap, zero, copy or move the next. Nothing places,
    /// evicts or sizes, and what lands is the next drain's to report.
    pub(in crate::render) fn advance_awaited_resize(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        sh: &crate::render::sh_volume::ShVolumeResources,
        selection_weights: &wgpu::Buffer,
        left: ShLeft,
    ) -> Result<(), ShResidencyDrainError> {
        self.release_retired_generations();
        // Requests land in order, so a slice may wait behind an install's.
        self.land_stream(queue, Some(ONE_SLICE))?;
        if self.clearing() {
            return Ok(());
        }
        self.advance_swap(device, queue, sh, selection_weights)?;
        self.close_swapped_growth();
        self.growth.lane.open_drain(left.zeroes);
        match self.growth.open.as_ref().map(|open| &open.phase) {
            Some(Phase::Creating { .. } | Phase::Spreading { .. }) => {
                self.advance_generation(device, queue, sh, selection_weights, None)
            }
            Some(Phase::Clearing { .. }) => {
                self.budget = DrainBudget::leftover(&DrainLimits {
                    time: Some(Duration::ZERO),
                    ..self.limits.clone()
                });
                let nothing_leaves = Departures::new(Vec::new());
                let cleared = self.clear_for_shrink(device, queue, sh, &nothing_leaves);
                self.budget = DrainBudget::unlimited();
                cleared
            }
            Some(_) => Ok(()),
            None => {
                // The old generation's drop reports to the lane.
                let _ = self.growth.lane.poll();
                self.note_retired_step();
                Ok(())
            }
        }
    }

    /// Whether an open shrink waits on optional clusters to leave, which only
    /// a drain that names them can do.
    pub(in crate::render) fn shrink_waits_on_victims(&self) -> bool {
        self.growth.wants_victims()
    }
}

impl super::ShGrowth {
    /// The last request of any kind that must land before the size change goes
    /// on, 0 for none: a shrink's first move follows all sent before it began,
    /// and an old generation outlives every request that names it.
    fn waits_on_request(&self) -> u64 {
        let clearing = match self.open.as_ref().map(|open| &open.phase) {
            Some(Phase::Clearing { cursor }) => cursor.after,
            _ => 0,
        };
        let retiring = self.retirements.iter().map(|pending| pending.through);
        retiring.fold(clearing, u64::max)
    }
}

/// A landing always submits its first slice: this bound leaves room for no
/// other.
const ONE_SLICE: LandingBound = LandingBound {
    bound: SliceBound {
        bytes: 0,
        copies: 0,
    },
    landed: LandedSlices {
        slices: 0,
        bytes: 0,
        copies: 0,
    },
};
