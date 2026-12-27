// A growth spread across drains: the upload thread creates the next generation, live layers copy into it a bounded slice a drain, and the swap makes it live.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//
// The drain that grows a pool, whether it lands the worker's chain or grows
// after a jam on the frame thread, asks for the next generation and plans no
// copy. Its pairs' seats past the live layers become held room, and the level
// holds still until the swap. The caller hands the request to its upload
// thread once nothing can fail the drain, and offers the generation back once
// it is created and every layer no copy will write is zeroed. From that drain
// on, each held drain plans the copy of the next slice of live layers into it,
// never more than the bound, after any repack copies still spreading. The new
// generation goes live, and the old one retires, in the drain that plans the
// last slice, or, where slices land later (`landing_hold`), in the drain that
// lands it. Until then the model reports the live generation's layers and
// headroom. A from-empty reset drops a generation not yet swapped: the pool's
// layers go back to the live generation's. So does a held drain after the
// caller gave a generation up, its jobs failing past their retries; that pool
// then grows no further until its gate lifts, as after a chain at the device
// limit.
//
// That is `GrowthHold::ThroughSwap`. Under the other holds a growth is sized
// before it is asked for (`sized_growth`), and the pool's layer count is the
// live generation's until the swap. `GrowthHold::OnceBegun` then copies in
// held drains, as above. Under `GrowthHold::WhilePlanning` the level installs
// beside the copy: slices run in unheld drains, ahead of the drain's pairs,
// and a pair uploaded after its layer's slice carries a second write
// (`second_writes`).

use postretro_level_format::lightmap_pool::{PerPool, PoolKind};

use super::plan::PoolGrowth;
use super::sized_growth::{GrowthHold, SizedGrowth};
use super::{JournalOp, LightmapPoolModel, PoolOccupancy};
use crate::streaming_gpu_limits::streaming_gpu_limits;

/// One drain's copies of live layers into a growing generation: layers
/// `first..first + count` of the live generation, at the same index. The
/// slice that copies the last live layer swaps: the grown generation goes
/// live once those copies are submitted, and the old one retires behind them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GrowthSlice {
    pub growth: PoolGrowth,
    pub first: u32,
    pub count: u32,
    pub swap: bool,
}

/// A generation asked for and not yet live.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PendingGrowth {
    growth: PoolGrowth,
    /// The caller offered it created and zeroed.
    arrived: bool,
    /// Live layers already copied into it.
    copied: u32,
    /// The caller gave it up: the next held drain drops it.
    abandoned: bool,
    /// The layers a planned regrow (`resize`) was asked for, which its pool's
    /// limit may cut. Sized to no pair: its layers become the pool's at the
    /// swap, whatever holds the level meanwhile.
    asked: Option<u32>,
}

/// A pool whose generation was given up: its layer limit stands at its live
/// layers until its gate lifts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct GrowthCap {
    /// The pool's layer limit before the cap.
    max_layers: u32,
    /// Its gate before the give-up set one, for the drain's undo.
    gate: Option<u64>,
}

#[derive(Debug, Default)]
pub(super) struct GrowthSpread {
    /// Growth spreads across drains: the renderer's choice. The level
    /// compiler's dry run and the harnesses grow in the drain.
    pub(super) on: bool,
    /// What holds the level while a pool grows, and what does once nothing
    /// open began under that.
    pub(super) hold: GrowthHold,
    pub(super) next_hold: GrowthHold,
    /// Each pool's growth sized and not begun.
    pub(super) sized: PerPool<Option<SizedGrowth>>,
    /// The caller lets no sized growth begin.
    pub(super) refused: bool,
    /// What the caller permits is the growths sized when it did, and no
    /// later one.
    pub(super) permits_sized: bool,
    pending: PerPool<Option<PendingGrowth>>,
    /// Live layers a drain copies:
    /// [`StreamingGpuLimits::growth_layers_per_drain`](crate::streaming_gpu_limits::StreamingGpuLimits::growth_layers_per_drain)
    /// outside tests.
    layers_per_drain: Option<u32>,
    capped: PerPool<Option<GrowthCap>>,
}

impl GrowthSpread {
    pub(super) fn any_pending(&self) -> bool {
        self.pending.lightmap.is_some() || self.pending.mask.is_some()
    }
}

impl LightmapPoolModel {
    /// Spread every growth across drains from now on: the renderer's choice.
    /// The level compiler's dry run and the harnesses grow in one drain.
    pub fn spread_growth(&mut self) {
        self.growth_spread.on = true;
    }

    /// Whether growth spreads across drains.
    pub fn growth_spreads(&self) -> bool {
        self.growth_spread.on
    }

    /// The live layers a drain copies, for a test that slices small pools.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_growth_layers_per_drain(&mut self, layers: u32) {
        assert!(layers > 0, "a drain copies at least one layer");
        self.growth_spread.layers_per_drain = Some(layers);
    }

    fn growth_layers_per_drain(&self) -> u32 {
        self.growth_spread
            .layers_per_drain
            .unwrap_or(streaming_gpu_limits().growth_layers_per_drain)
    }

    /// `kind`'s generation asked for and not yet live.
    pub fn growing(&self, kind: PoolKind) -> Option<PoolGrowth> {
        self.growth_spread.pending[kind].map(|pending| pending.growth)
    }

    /// Whether any pool's next generation is asked for and not yet live.
    pub fn growth_pending(&self) -> bool {
        self.growth_spread.any_pending()
    }

    /// Live layers of `kind` whose copy into its growing generation is asked
    /// for: an upload into one of them needs a second write.
    pub(super) fn growth_layers_asked(&self, kind: PoolKind) -> u32 {
        self.growth_spread.pending[kind].map_or(0, |pending| pending.copied)
    }

    /// Layers of `kind`'s live generation: a growing pool's model may already
    /// hold the grown count, and its textures do not until the swap.
    pub fn live_layers(&self, kind: PoolKind) -> u32 {
        self.growing(kind)
            .map_or(self.pools[kind].layers, |growth| growth.from_layers)
    }

    /// What `kind`'s live generation's usable layers hold now: a growing
    /// pool's layers past them have no texture yet, and count nowhere.
    pub fn occupancy(&self, kind: PoolKind) -> PoolOccupancy {
        self.pools[kind].occupancy(self.live_layers(kind))
    }

    /// The caller has `kind`'s next generation created, and every layer no
    /// slice copies whole zeroed: a growth's at or past the live count, and
    /// all of a shrink's, whose second table is created with it. Drains copy
    /// into it from the next one on. Not part of any drain: an abort keeps it.
    pub fn generation_arrived(&mut self, kind: PoolKind) {
        if self.resize.shrinks(kind) {
            return self.shrink_arrived();
        }
        let pending = self.growth_spread.pending[kind]
            .as_mut()
            .expect("a generation arrives for a growth asked for");
        pending.arrived = true;
    }

    /// The caller gave up building `kind`'s next generation: its jobs failed
    /// past their retries. The next drain drops it, and the level stops
    /// holding for it. Not part of any drain: an abort keeps it.
    pub fn abandon_generation(&mut self, kind: PoolKind) {
        if self.resize.shrinks(kind) {
            return self.abandon_shrink();
        }
        let pending = self.growth_spread.pending[kind]
            .as_mut()
            .expect("a generation given up was asked for");
        pending.abandoned = true;
    }

    /// Whether `kind`'s pool grows no further, its last generation given up,
    /// until its gate lifts.
    pub fn growth_abandoned(&self, kind: PoolKind) -> bool {
        self.growth_spread.capped[kind].is_some()
    }

    /// Whether a planned regrow of `kind` is begun and not yet live.
    pub fn regrows(&self, kind: PoolKind) -> bool {
        self.regrowing_to(kind).is_some()
    }

    /// The layers that regrow was asked for.
    pub(super) fn regrowing_to(&self, kind: PoolKind) -> Option<u32> {
        self.growth_spread.pending[kind]?.asked
    }

    /// Whether the pool's layer count stays the live generation's until
    /// `pending` swaps.
    fn adds_layers_at_swap(&self, pending: PendingGrowth) -> bool {
        pending.asked.is_some() || self.sizes_growth_apart()
    }

    /// Usable layers the pool's model holds while `pending` is begun.
    fn layers_while_growing(&self, pending: PendingGrowth) -> u32 {
        match self.adds_layers_at_swap(pending) {
            true => pending.growth.from_layers,
            false => pending.growth.to_layers,
        }
    }

    /// Ask for `kind`'s next generation, and copy nothing yet. `asked`: the
    /// layers of a regrow no pair waits on.
    pub(super) fn start_growth(&mut self, kind: PoolKind, growth: PoolGrowth, asked: Option<u32>) {
        debug_assert!(
            self.growth_spread.pending[kind].is_none(),
            "one generation a pool asked for at a time"
        );
        self.growth_spread.pending[kind] = Some(PendingGrowth {
            growth,
            arrived: false,
            copied: 0,
            abandoned: false,
            asked,
        });
        self.plan.pools[kind].growth_request = Some(growth);
    }

    /// Every growth this drain planned becomes a request.
    pub(super) fn request_growths(&mut self) {
        for kind in PoolKind::ALL {
            if let Some(growth) = self.plan.pools[kind].growth.take() {
                self.start_growth(kind, growth, None);
                self.journal.push(JournalOp::BeginGrowth { kind });
            }
        }
    }

    /// A frame-thread growth's drain: its growths become requests, and the
    /// pairs `list` seated become held room, since nothing lands in either
    /// pool until the swap. A pair the growth could not serve, behind a
    /// retiring generation or at the device limit, deferred and is a jam.
    pub(super) fn hold_for_growth(&mut self, list: &[u32]) {
        self.request_growths();
        for &block in list {
            if !self.is_resident(block) {
                self.deferred_stamp[block as usize] = self.drain;
                continue;
            }
            for (kind, item) in self.halves(block) {
                self.seat_as_room(kind, item);
            }
            self.plan.deferred.push(block);
        }
        self.scratch.holding = true;
    }

    /// `item`, seated this drain, holds its seat as room instead: its texels
    /// stay with the controller.
    pub(super) fn seat_as_room(&mut self, kind: PoolKind, item: u32) {
        let pool = &mut self.pools[kind];
        let slot = pool.detach(item);
        pool.hold_room(item, slot);
        self.journal
            .push(JournalOp::SeatAsRoom { kind, item, slot });
    }

    /// The drain's slice of each arrived generation's live layers, once
    /// no repack copy is left to record: the copies run in the live
    /// generation first, so its layers copy over as the repack left them.
    pub(super) fn slice_growths(&mut self) {
        if self.scratch.spread_due || self.repack_spreading() {
            return;
        }
        self.drop_abandoned_growths();
        let per_drain = self.growth_layers_per_drain();
        for kind in PoolKind::ALL {
            let Some(pending) = self.growth_spread.pending[kind] else {
                continue;
            };
            if !pending.arrived || pending.abandoned {
                continue;
            }
            let from = pending.growth.from_layers;
            let first = pending.copied;
            if first == from {
                // Every copy is asked for; the last has yet to land.
                continue;
            }
            let left = self.left.map_or(per_drain, |left| left.growth_layers[kind]);
            let count = per_drain.min(left).min(from - first);
            if count == 0 {
                // The running level's drain copied this pool's layers.
                continue;
            }
            let swap = first + count == from;
            self.plan.pools[kind].growth_slice = Some(super::GrowthSlice {
                growth: pending.growth,
                first,
                count,
                swap,
            });
            self.journal.push(JournalOp::GrowthSlice {
                kind,
                previous: first,
            });
            if swap && !self.landing_hold.later {
                let compaction_spent = self.pools[kind].room.compaction_spent;
                self.make_generation_live(kind);
                self.plan.pools[kind].generation_live = true;
                self.plan.pools[kind].regrew = pending.asked.is_some();
                self.journal.push(JournalOp::SwapGeneration {
                    kind,
                    pending,
                    compaction_spent,
                });
            } else if let Some(pending) = self.growth_spread.pending[kind].as_mut() {
                pending.copied = first + count;
            }
        }
    }

    /// `kind`'s grown generation is live: every live layer is in it, and the
    /// old one retires. Where the pool kept its layer count through the copy,
    /// the grown layers become the pool's here, with what a held growth takes
    /// at its plan: a fresh compaction, and room held for the targets without
    /// any, by the next room-holding step.
    pub(super) fn make_generation_live(&mut self, kind: PoolKind) {
        let pending = self.growth_spread.pending[kind]
            .take()
            .expect("a generation goes live once asked for");
        self.retiring[kind] = true;
        if self.adds_layers_at_swap(pending) {
            let pool = &mut self.pools[kind];
            pool.layers = pending.growth.to_layers;
            pool.room.compaction_spent = false;
            pool.roomless.note_freed();
            self.room_left[kind] = true;
        }
    }

    /// A from-empty reset drops every generation not yet live, a shrink's
    /// among them, and every size not begun: each pool's layers return to the
    /// live generation's before the reset empties it.
    pub(super) fn drop_growths(&mut self) {
        self.drop_shrink();
        self.drop_sized_growths();
        for kind in PoolKind::ALL {
            let Some(pending) = self.growth_spread.pending[kind].take() else {
                continue;
            };
            self.pools[kind].layers = pending.growth.from_layers;
            self.plan.pools[kind].growth_dropped = true;
            self.journal.push(JournalOp::DropGrowth { kind, pending });
        }
    }

    /// The drain drops each generation the caller gave up, as a
    /// from-empty reset does: the pool's layers return to the live
    /// generation's. The room held past them goes back, so the pairs that
    /// waited on it come back once the hold ends, and the pool is gated as a
    /// chain that failed at the device limit is: no chain until a resident
    /// mandatory or visible block leaves demand, or demand falls a layer.
    /// Its layer limit stands at its live layers until then, so no growth on
    /// the frame thread asks for what failed. Walks the pool's items once, as
    /// the room walk after a growth does. Lent pools wait a drain.
    fn drop_abandoned_growths(&mut self) {
        for kind in PoolKind::ALL {
            let Some(pending) = self.growth_spread.pending[kind] else {
                continue;
            };
            if !pending.abandoned || self.pools.is_lent() {
                continue;
            }
            let from = pending.growth.from_layers;
            let pool = &self.pools[kind];
            debug_assert!(
                pool.resident_items()
                    .iter()
                    .all(|&item| pool.slot(item).is_some_and(|slot| slot.layer < from)),
                "nothing lands past the live layers before the swap"
            );
            // Nothing holds room past the live layers where the pool's count
            // never passed them.
            let held_past: Vec<u32> = match pool.layers > from {
                false => Vec::new(),
                true => pool
                    .items()
                    .iter()
                    .filter(|&&item| pool.room.slot(item).is_some_and(|slot| slot.layer >= from))
                    .map(|&item| kind.block_of(item))
                    .collect(),
            };
            for block in held_past {
                self.return_room(block);
            }
            self.growth_spread.pending[kind] = None;
            self.growth_spread.capped[kind] = Some(GrowthCap {
                max_layers: self.pools[kind].max_layers,
                gate: self.plan_state.gate[kind],
            });
            let pool = &mut self.pools[kind];
            pool.layers = from;
            pool.max_layers = from;
            self.plan_state.gate[kind] = Some(self.plan_state.demand_texels[kind]);
            self.plan.pools[kind].growth_dropped = true;
            self.journal.push(JournalOp::DropGrowth { kind, pending });
        }
    }

    /// Once a drain's targets are applied: a pool capped after a given-up
    /// generation may grow again if its gate lifted, by its demand or a reset.
    /// Ahead of the pairs, so a chain they ask for plans past the cap: landed,
    /// it would gate the pool at that cap for good.
    pub(super) fn lift_growth_caps(&mut self) {
        for kind in PoolKind::ALL {
            if self.growth_spread.capped[kind].is_none()
                || self.plan_state.gate[kind].is_some()
                || self.pools.is_lent()
            {
                continue;
            }
            if let Some(cap) = self.growth_spread.capped[kind].take() {
                let pool = &mut self.pools[kind];
                let limit = std::mem::replace(&mut pool.max_layers, cap.max_layers);
                self.journal.push(JournalOp::LiftCap { kind, cap, limit });
            }
        }
    }

    /// Undo of [`JournalOp::LiftCap`]: the pool stops at `limit` layers again.
    pub(super) fn restore_cap(&mut self, kind: PoolKind, cap: GrowthCap, limit: u32) {
        self.pools[kind].max_layers = limit;
        self.growth_spread.capped[kind] = Some(cap);
    }

    /// Undo of [`JournalOp::BeginGrowth`].
    pub(super) fn withdraw_growth(&mut self, kind: PoolKind) {
        self.growth_spread.pending[kind] = None;
        self.plan.pools[kind].growth_request = None;
    }

    /// Undo of [`JournalOp::GrowthSlice`]: `previous` layers copied.
    pub(super) fn rewind_growth(&mut self, kind: PoolKind, previous: u32) {
        if let Some(pending) = self.growth_spread.pending[kind].as_mut() {
            pending.copied = previous;
        }
        self.plan.pools[kind].growth_slice = None;
    }

    /// Undo of [`JournalOp::SwapGeneration`]: the growth pends again, and
    /// the old generation, live again, does not retire.
    pub(super) fn unswap_generation(
        &mut self,
        kind: PoolKind,
        pending: PendingGrowth,
        compaction_spent: bool,
    ) {
        self.growth_spread.pending[kind] = Some(pending);
        self.retiring[kind] = false;
        let layers = self.layers_while_growing(pending);
        let pool = &mut self.pools[kind];
        pool.layers = layers;
        pool.room.compaction_spent = compaction_spent;
    }

    /// Undo of [`JournalOp::DropGrowth`], once the reset's own undo ran, or
    /// before the room a given-up generation's drop returned is held again.
    pub(super) fn undrop_growth(&mut self, kind: PoolKind, pending: PendingGrowth) {
        if pending.abandoned
            && let Some(cap) = self.growth_spread.capped[kind].take()
        {
            self.pools[kind].max_layers = cap.max_layers;
            self.plan_state.gate[kind] = cap.gate;
        }
        self.pools[kind].layers = self.layers_while_growing(pending);
        self.growth_spread.pending[kind] = Some(pending);
    }

    /// Live layers copied into `kind`'s growing generation so far.
    #[cfg(test)]
    pub(super) fn growth_layers_copied(&self, kind: PoolKind) -> Option<u32> {
        self.growth_spread.pending[kind].map(|pending| pending.copied)
    }
}
