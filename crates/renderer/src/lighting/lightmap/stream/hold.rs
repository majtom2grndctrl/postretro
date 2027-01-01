// A pool's size change holding the level: how it holds, which growths may begin, and what a hold's end hands back.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use postretro_level_loader::LightmapDrainBatch;
use postretro_render_cpu::lightmap_pool::GrowthHold;

use super::{LightmapStreamState, install_job};

/// What a hold's waiters brought in one batch: pairs, and their bytes.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct WaiterLoad {
    pairs: u64,
    bytes: u64,
}

impl WaiterLoad {
    pub(super) fn of(batch: &LightmapDrainBatch) -> Self {
        let mut load = Self::default();
        for prepared in &batch.ready {
            if batch.waiters.binary_search(&prepared.block).is_ok() {
                load.pairs += 1;
                load.bytes += install_job::payload_bytes(&prepared.payload) as u64;
            }
        }
        load
    }
}

impl LightmapStreamState {
    /// Count the level hold this drain left, and what the first batch after
    /// one carried: the withheld target delta and the waiters' uncharged
    /// bytes. `was_held`: the level was held before this drain, and no new
    /// generation's reset ended the hold.
    pub(super) fn record_hold(
        &mut self,
        batch: &LightmapDrainBatch,
        waiters: WaiterLoad,
        was_held: bool,
    ) {
        let held = self.model.level_held();
        let c = &mut self.counters;
        c.held_drains += u64::from(held);
        if std::mem::take(&mut self.post_hold_due) {
            let reset = batch.target_reset.as_ref().map_or(0, Vec::len);
            c.post_hold_target_deltas +=
                (reset + batch.target_set.len() + batch.target_remove.len()) as u64;
        }
        c.waiter_pairs += waiters.pairs;
        c.waiter_bytes += waiters.bytes;
        self.post_hold_due = was_held && !held;
    }

    /// How a pool's size change holds the level from now on: one already
    /// open finishes as it began.
    pub(crate) fn hold_growth(&mut self, hold: GrowthHold) {
        self.model.hold_growth(hold);
    }

    /// Whether a size change waits for what its failed job made to leave the
    /// ledger, which only a frame's end lets it do.
    pub(crate) fn waits_on_failed_job(&self) -> bool {
        self.growth.waits_on_failed_job()
    }

    /// Whether a growth sized apart may begin, until said otherwise.
    pub(crate) fn permit_growth(&mut self, permitted: bool) {
        self.model.permit_growth(permitted);
    }

    /// Permit the growths sized now, and none sized later.
    pub(crate) fn permit_sized_growths(&mut self) {
        self.model.permit_sized_growths();
    }

    /// The creation jobs still to fail with their generation made.
    #[cfg(test)]
    pub(crate) fn built_creations_to_fail(&mut self) -> &mut u32 {
        &mut self.growth.fail_built_creations
    }
}
