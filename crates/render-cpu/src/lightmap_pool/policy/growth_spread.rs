// A growth spread across drains: the upload thread creates the next generation, live layers copy into it a bounded slice a drain, and the swap makes it live.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//
// The drain that grows a pool, whether it lands the worker's chain or grows
// after a jam on the frame thread, asks for the next generation and records
// no copy. Its pairs' seats past the live layers become held room, and the
// level holds still until the swap. The caller hands the request to its
// upload thread once the drain submits, and offers the generation back once
// it is created and every layer no copy will write is zeroed. From that drain
// on, each held drain copies the next slice of live layers into it, never
// more than the bound, after any repack copies still spreading. The drain of
// the last slice makes the new generation live and retires the old one. Until
// then the model reports the live generation's layers and headroom. A
// from-empty reset drops a generation not yet swapped: the pool's layers go
// back to the live generation's.

use postretro_level_format::lightmap_pool::{PerPool, PoolKind};

use super::plan::PoolGrowth;
use super::{JournalOp, LightmapPoolModel};

/// Live layers one drain copies into a growing generation, per pool. About
/// 150 µs of GPU work on the 1660 Super for a pool of this level's formats,
/// inside lightmap's GPU share; the zeroing of the layers no copy writes is
/// paced to the same count a drain.
pub const GROWTH_LAYERS_PER_DRAIN: u32 = 2;

/// One drain's copies of live layers into a growing generation: layers
/// `first..first + count` of the live generation, at the same index. The
/// slice that copies the last live layer swaps: the grown generation goes
/// live after this drain's submission, and the old one retires behind it.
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
}

#[derive(Debug, Default)]
pub(super) struct GrowthSpread {
    /// Growth spreads across drains: the renderer's choice. The level
    /// compiler's dry run and the harnesses grow in the drain.
    pub(super) on: bool,
    pending: PerPool<Option<PendingGrowth>>,
    /// Live layers a drain copies: [`GROWTH_LAYERS_PER_DRAIN`] outside tests.
    layers_per_drain: Option<u32>,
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
            .unwrap_or(GROWTH_LAYERS_PER_DRAIN)
    }

    /// `kind`'s generation asked for and not yet live.
    pub fn growing(&self, kind: PoolKind) -> Option<PoolGrowth> {
        self.growth_spread.pending[kind].map(|pending| pending.growth)
    }

    /// Whether any pool's next generation is asked for and not yet live: the
    /// level holds meanwhile.
    pub fn growth_pending(&self) -> bool {
        PoolKind::ALL
            .iter()
            .any(|&kind| self.growth_spread.pending[kind].is_some())
    }

    /// Layers of `kind`'s live generation: a growing pool's model already
    /// holds the grown count, and its textures do not until the swap.
    pub fn live_layers(&self, kind: PoolKind) -> u32 {
        self.growing(kind)
            .map_or(self.pools[kind].layers, |growth| growth.from_layers)
    }

    /// The caller has `kind`'s next generation created, and every layer at
    /// or past the live count zeroed: held drains copy live layers into it
    /// from the next drain on. Not part of any drain: an abort keeps it.
    pub fn generation_arrived(&mut self, kind: PoolKind) {
        let pending = self.growth_spread.pending[kind]
            .as_mut()
            .expect("a generation arrives for a growth asked for");
        pending.arrived = true;
    }

    /// The drain grew `kind` to `growth`: ask for its next generation, and
    /// copy nothing yet.
    fn begin_growth(&mut self, kind: PoolKind, growth: PoolGrowth) {
        debug_assert!(
            self.growth_spread.pending[kind].is_none(),
            "one generation a pool asked for at a time"
        );
        self.growth_spread.pending[kind] = Some(PendingGrowth {
            growth,
            arrived: false,
            copied: 0,
        });
        let plan = &mut self.plan.pools[kind];
        plan.growth = None;
        plan.growth_request = Some(growth);
        self.journal.push(JournalOp::BeginGrowth { kind });
    }

    /// Every growth this drain planned becomes a request.
    pub(super) fn request_growths(&mut self) {
        for kind in PoolKind::ALL {
            if let Some(growth) = self.plan.pools[kind].growth {
                self.begin_growth(kind, growth);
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
                let pool = &mut self.pools[kind];
                let slot = pool.detach(item);
                pool.hold_room(item, slot);
                self.journal
                    .push(JournalOp::SeatAsRoom { kind, item, slot });
            }
            self.plan.deferred.push(block);
        }
        self.scratch.holding = true;
    }

    /// A held drain's slice of each arrived generation's live layers, once
    /// no repack copy is left to record: the copies run in the live
    /// generation first, so its layers copy over as the repack left them.
    pub(super) fn slice_growths(&mut self) {
        if self.scratch.spread_due || self.repack_spreading() {
            return;
        }
        let per_drain = self.growth_layers_per_drain();
        for kind in PoolKind::ALL {
            let Some(pending) = self.growth_spread.pending[kind] else {
                continue;
            };
            if !pending.arrived {
                continue;
            }
            let from = pending.growth.from_layers;
            let first = pending.copied;
            let count = per_drain.min(from - first);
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
            if swap {
                self.growth_spread.pending[kind] = None;
                self.retiring[kind] = true;
                self.journal
                    .push(JournalOp::SwapGeneration { kind, pending });
            } else if let Some(pending) = self.growth_spread.pending[kind].as_mut() {
                pending.copied = first + count;
            }
        }
    }

    /// A from-empty reset drops every generation not yet live: each pool's
    /// layers return to the live generation's before the reset empties it.
    pub(super) fn drop_growths(&mut self) {
        for kind in PoolKind::ALL {
            let Some(pending) = self.growth_spread.pending[kind].take() else {
                continue;
            };
            self.pools[kind].layers = pending.growth.from_layers;
            self.plan.pools[kind].growth_dropped = true;
            self.journal.push(JournalOp::DropGrowth { kind, pending });
        }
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
    pub(super) fn unswap_generation(&mut self, kind: PoolKind, pending: PendingGrowth) {
        self.growth_spread.pending[kind] = Some(pending);
        self.retiring[kind] = false;
    }

    /// Undo of [`JournalOp::DropGrowth`], once the reset's own undo ran.
    pub(super) fn undrop_growth(&mut self, kind: PoolKind, pending: PendingGrowth) {
        self.pools[kind].layers = pending.growth.to_layers;
        self.growth_spread.pending[kind] = Some(pending);
    }

    /// Live layers copied into `kind`'s growing generation so far.
    #[cfg(test)]
    pub(super) fn growth_layers_copied(&self, kind: PoolKind) -> Option<u32> {
        self.growth_spread.pending[kind].map(|pending| pending.copied)
    }
}
