// A growth whose size came back and whose generation is not asked for yet, and what holds the level while a pool grows.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)
//
// Under `GrowthHold::WhilePlanning` a growth is sized first and begun apart.
// Sizing gives back the seats the plan took past the live layers, so the
// pool's layer count stays the live generation's, and nothing places past it,
// until the swap adds the grown layers. A sized growth begins in the first
// drain its caller permits and no repack is out in. Until it does, the level
// installs what fits, and a pair that asks again reuses the size: only a
// changed mandatory or visible demand drops it, for the next ask to size anew.
//
// A repack moves blocks inside a pool that a growth copies layer by layer, so
// a level never runs both, in either pool. A pair that would need a repack
// while a size change is open waits for its swap (`swap_wait`).

use postretro_level_format::lightmap_pool::{PerPool, PoolKind};

use super::plan::PoolGrowth;
use super::{JournalOp, LightmapPoolModel};

/// How long a spread growth holds the level.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GrowthHold {
    /// From the drain that asks for its plan to the drain that swaps it in.
    #[default]
    ThroughSwap,
    /// Only while the planning worker sizes it. Installs and evictions go on
    /// beside its copy, and reach both generations.
    WhilePlanning,
}

impl LightmapPoolModel {
    /// Hold the level through a spread growth as `hold` says from now on.
    /// Not while one is open.
    pub fn hold_growth(&mut self, hold: GrowthHold) {
        assert!(
            !self.size_change_open(),
            "a growth keeps the hold it was sized under"
        );
        self.growth_spread.hold = hold;
    }

    /// Whether a sized growth may begin, until said otherwise: permitted by
    /// default. A caller that weighs each growth refuses standing, reads
    /// [`sized_growths`](Self::sized_growths) after a drain, and permits the
    /// next drain to begin them. One answer covers every pool sized, since
    /// one ask can grow both. A growth that holds through its swap never asks.
    pub fn permit_growth(&mut self, permitted: bool) {
        self.growth_spread.refused = !permitted;
    }

    /// Each pool's growth sized and not begun.
    /// [`DrainPlan::awaiting_swap`](super::DrainPlan::awaiting_swap) says
    /// whether a pair of the last drain still needs it.
    pub fn sized_growths(&self) -> PerPool<Option<PoolGrowth>> {
        self.growth_spread.sized
    }

    /// Whether a pool's size change is sized or begun, and not yet swapped.
    /// While it is, the level asks for no chain and runs no repack.
    pub fn size_change_open(&self) -> bool {
        self.growth_pending()
            || self.growth_spread.sized.lightmap.is_some()
            || self.growth_spread.sized.mask.is_some()
    }

    /// Whether growths copy with the level unheld.
    pub(super) fn grows_unheld(&self) -> bool {
        self.growth_spread.on && self.growth_spread.hold == GrowthHold::WhilePlanning
    }

    /// Usable layers `kind`'s model holds while `growth` is begun.
    pub(super) fn layers_while_growing(&self, growth: PoolGrowth) -> u32 {
        match self.growth_spread.hold {
            GrowthHold::ThroughSwap => growth.to_layers,
            GrowthHold::WhilePlanning => growth.from_layers,
        }
    }

    /// Take back the layers each planned growth added, and every seat of
    /// `pairs` past the live ones. Such a pair keeps its other seats as held
    /// room, so it lands whole once the swap makes room for the rest. The
    /// plan still names each growth: its size. A dropped request's worker
    /// stops at its next check, its scratch model never landed.
    pub(super) fn shelve_growths(&mut self, pairs: &[u32]) {
        for kind in PoolKind::ALL {
            let Some(growth) = self.plan.pools[kind].growth else {
                continue;
            };
            let pool = &mut self.pools[kind];
            pool.layers = growth.from_layers;
            // The texture is allocated when the growth begins.
            pool.texture_allocations -= 1;
            self.journal.push(JournalOp::ShelveLayers {
                kind,
                layers: growth.to_layers,
            });
        }
        for &block in pairs {
            if self.cancelled_before_step() {
                return;
            }
            let past = self.halves(block).any(|(kind, item)| {
                let pool = &self.pools[kind];
                pool.slot(item)
                    .is_some_and(|slot| slot.layer >= pool.layers)
            });
            if !past {
                continue;
            }
            for (kind, item) in self.halves(block) {
                match self.pools[kind].slot(item) {
                    Some(slot) if slot.layer >= self.pools[kind].layers => {
                        self.release_item(kind, item, super::EvictionReason::Pressure);
                    }
                    Some(_) => self.seat_as_room(kind, item),
                    None => {}
                }
            }
        }
    }

    /// Each growth the drain's plan names becomes sized: a landed chain's, or
    /// one planned in the drain, its layers already shelved.
    pub(super) fn size_growths(&mut self) {
        for kind in PoolKind::ALL {
            let plan = &mut self.plan.pools[kind];
            let Some(growth) = plan.growth.take() else {
                continue;
            };
            plan.growth_sized = Some(growth);
            debug_assert_eq!(self.pools[kind].layers, growth.from_layers);
            self.growth_spread.sized[kind] = Some(growth);
            self.journal.push(JournalOp::SizeGrowth { kind });
        }
    }

    /// A drain that planned a growth on the frame thread sizes it, and the
    /// pairs of `list` it seated past the live layers wait for the swap. The
    /// rest of the pairs it seated land in this drain.
    pub(super) fn size_drain_growths(&mut self, list: &[u32]) {
        self.shelve_growths(list);
        self.size_growths();
        for &block in list {
            if !self.is_resident(block)
                && !self.plan.deferred.contains(&block)
                && !self.plan.cut.contains(&block)
            {
                self.await_swap(block);
            }
        }
        self.begin_sized_growths();
    }

    /// Ask for the generation of every sized growth, if the caller permits it
    /// and the level's last repack copy has landed.
    pub(super) fn begin_sized_growths(&mut self) {
        let repacks = PoolKind::ALL.iter().any(|&kind| {
            let plan = &self.plan.pools[kind];
            plan.repack.is_some() || !plan.copies.is_empty()
        });
        // Where slices land in their own drain, a slice this drain recorded
        // is down before anything a later one asks for.
        let repack_out = self.scratch.spread_due
            || self.repack_spreading()
            || self.landing_hold.slices_out()
            || (self.landing_hold.later && repacks);
        if self.growth_spread.refused || repack_out {
            return;
        }
        for kind in PoolKind::ALL {
            let Some(growth) = self.growth_spread.sized[kind].take() else {
                continue;
            };
            self.start_growth(kind, growth);
            self.pools[kind].texture_allocations += 1;
            self.journal.push(JournalOp::BeginSized { kind, growth });
        }
    }

    /// The mandatory or visible demand changed, or a reset emptied it: no
    /// sized growth fits it any longer.
    pub(super) fn drop_sized_growths(&mut self) {
        for kind in PoolKind::ALL {
            if let Some(growth) = self.growth_spread.sized[kind].take() {
                self.journal.push(JournalOp::DropSized { kind, growth });
            }
        }
    }

    /// Undo of [`JournalOp::ShelveLayers`].
    pub(super) fn unshelve_layers(&mut self, kind: PoolKind, layers: u32) {
        let pool = &mut self.pools[kind];
        pool.layers = layers;
        pool.texture_allocations += 1;
    }

    /// Undo of [`JournalOp::SizeGrowth`].
    pub(super) fn unsize_growth(&mut self, kind: PoolKind) {
        self.growth_spread.sized[kind] = None;
        self.plan.pools[kind].growth_sized = None;
    }

    /// Undo of [`JournalOp::DropSized`].
    pub(super) fn restore_sized(&mut self, kind: PoolKind, growth: PoolGrowth) {
        self.growth_spread.sized[kind] = Some(growth);
    }

    /// Undo of [`JournalOp::BeginSized`]: sized again, and asked for by none.
    pub(super) fn unbegin_sized(&mut self, kind: PoolKind, growth: PoolGrowth) {
        self.withdraw_growth(kind);
        self.pools[kind].texture_allocations -= 1;
        self.growth_spread.sized[kind] = Some(growth);
    }
}
