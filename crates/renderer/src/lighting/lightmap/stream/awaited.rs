// A size change of a level beside the running one that the running level's needed growth waits on: whether it is under way, and its share of a frame that left that level's drain no room.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use postretro_level_loader::{DrainBounds, LightmapDrainBatch, LightmapLeft};
use postretro_render_cpu::lightmap_pool::{GrowthHold, PerPool, PoolKind};

use super::{DrainEffects, LightmapResidencyDrainError, LightmapStreamState};
use crate::render::GpuDevice;
use crate::render::uploads::UploadQueue;

/// Items of a pool whose reserved room changed: reserved, then returned.
#[derive(Debug, Default)]
pub(super) struct RoomChanges {
    reserved: Vec<u32>,
    returned: Vec<u32>,
}

impl RoomChanges {
    /// Follow with a later step's: an item is named once, as it last stood.
    fn follow(&mut self, reserved: &[u32], returned: &[u32]) {
        if self.reserved.is_empty() && self.returned.is_empty() {
            self.reserved.extend(reserved);
            self.returned.extend(returned);
            return;
        }
        self.returned.retain(|item| !reserved.contains(item));
        self.reserved.retain(|item| !returned.contains(item));
        self.reserved.extend(reserved);
        self.returned.extend(returned);
        for items in [&mut self.reserved, &mut self.returned] {
            items.sort_unstable();
            items.dedup();
        }
    }
}

impl LightmapStreamState {
    /// Whether a size change is begun and not over: planned on the worker,
    /// copying, or its old generation still retiring. A growth sized and made
    /// to wait is not one. Under [`GrowthHold::ThroughSwap`] a growth begins
    /// as its plan lands and asks nobody, so a plan out counts too.
    pub(crate) fn size_change_begun(&self) -> bool {
        let model = &self.model;
        let asks_nobody = model.plan_out() && model.growth_hold() == GrowthHold::ThroughSwap;
        model.held_for_resize()
            || asks_nobody
            || PoolKind::ALL.iter().any(|&kind| {
                model.growing(kind).is_some()
                    || model.shrinking(kind).is_some()
                    || model.retiring(kind)
            })
    }

    /// Whether the running level's needed growth waits on this level's size
    /// change, until said otherwise. Say it again once the change has asked
    /// for more: only what is out by now is raised.
    pub(crate) fn await_resize(&self, awaited: bool) {
        self.stream.raise_slices(awaited);
    }

    /// Whether a planned resize begun has yet to ask for its generation: a
    /// refusal lets it go.
    pub(crate) fn resize_plans(&self) -> bool {
        self.model.held_for_resize() && self.model.plan_out()
    }

    /// The size change's share of a frame, outside any drain: drop what the
    /// GPU is done with, land one drain's requests, ask for the next slice.
    /// Nothing places or evicts for a pair, and no change begins. What lands
    /// and moves is the next drain's to report.
    pub(crate) fn advance_awaited_resize(
        &mut self,
        device: &GpuDevice,
        queue: &UploadQueue,
        left: LightmapLeft,
    ) -> Result<DrainEffects, LightmapResidencyDrainError> {
        let resizes = self.model.held_for_resize() || self.model.growth_pending();
        if !resizes || !self.model.level_held() {
            self.release_retirements();
            return Ok(std::mem::take(&mut self.landed_effects));
        }
        let mut nothing = LightmapDrainBatch {
            generation: self.generation,
            content_tag: self.content_tag,
            bounds: DrainBounds::Left(left),
            ..LightmapDrainBatch::default()
        };
        self.run_drain(device, queue, &mut nothing)?;
        self.keep_room_changes();
        Ok(std::mem::take(&mut self.landed_effects))
    }

    fn keep_room_changes(&mut self) {
        for kind in PoolKind::ALL {
            let pool = &self.model.plan().pools[kind];
            self.owed_room[kind].follow(&pool.room_reserved, &pool.room_returned);
        }
    }

    /// The room the drain changed, and the steps since the last one:
    /// reserved, and returned.
    pub(super) fn take_room_changes(&mut self) -> (PerPool<Vec<u32>>, PerPool<Vec<u32>>) {
        self.keep_room_changes();
        let changes = std::mem::take(&mut self.owed_room);
        (
            PerPool {
                lightmap: changes.lightmap.reserved,
                mask: changes.mask.reserved,
            },
            PerPool {
                lightmap: changes.lightmap.returned,
                mask: changes.mask.returned,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_is_named_once_as_the_latest_step_left_it() {
        let mut changes = RoomChanges::default();
        changes.follow(&[1, 2], &[3, 4]);
        changes.follow(&[3], &[2, 5]);
        assert_eq!(changes.reserved, [1, 3]);
        assert_eq!(changes.returned, [2, 4, 5]);
    }
}
