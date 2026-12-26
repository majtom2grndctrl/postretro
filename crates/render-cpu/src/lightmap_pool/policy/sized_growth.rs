// A growth whose size came back and whose generation is not asked for yet, and what holds the level while a pool grows.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)
//
// Under any `GrowthHold` but `ThroughSwap` a growth is sized first and begun
// apart. Sizing gives back the seats the plan took past the live layers, so
// the pool's layer count stays the live generation's, and nothing places past
// it, until the swap adds the grown layers. A sized growth begins in the first
// drain its caller permits and no repack is out in. Until it does, nothing
// holds the level for it, the level installs what fits, and a pair that asks
// again reuses the size.
//
// The size covers more demand than it was asked for, by the pool margin. So it
// stands while the mandatory and visible demand stays within that, or falls
// less than a layer, and only a demand outside drops it, for the next ask to
// size anew: each sizing holds the level, and a camera on the move changes
// demand in every drain. It also drops once every item in demand has room
// without it.
//
// A repack moves blocks inside a pool that a growth copies layer by layer, so
// a level never runs both, in either pool. One plan can ask for both: the
// repack's copies land first, under its hold. A pair that would need a repack
// while a size change is open waits for its swap (`swap_wait`).

use postretro_level_format::lightmap_pool::{LIGHTMAP_POOL_MARGIN, PerPool, PoolKind};

use super::plan::PoolGrowth;
use super::{JournalOp, LightmapPoolModel};

/// How long a spread growth holds the level, a planned resize (`resize`) with
/// it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GrowthHold {
    /// From the drain that asks for its plan to the drain that swaps it in: a
    /// level alone, whose growth asks nobody. A planned resize holds as under
    /// [`OnceBegun`](Self::OnceBegun).
    #[default]
    ThroughSwap,
    /// While the planning worker sizes it, then from the drain that begins it
    /// to the drain that swaps it in: a level beside another, whose caller may
    /// make a sized growth wait. Nothing holds the level for one that waits. A
    /// planned resize holds from the drain that asks for its layout or its
    /// generation.
    OnceBegun,
    /// Only while the planning worker sizes it, or lays a shrink out. Installs
    /// and evictions go on beside its copy, and reach both generations. No
    /// caller in play chooses it: it is the remedy should a pause held to the
    /// swap outlast the residency lead.
    WhilePlanning,
}

/// A growth sized and not begun, and the pool's mandatory and visible demand,
/// in slot texels, over which its size stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SizedGrowth {
    pub(super) growth: PoolGrowth,
    /// Below this a repack may serve what waits: a layer under the demand
    /// sized for, as a pool stopped at the device limit tries again.
    from_texels: u64,
    to_texels: u64,
}

impl LightmapPoolModel {
    /// Hold the level through a spread resize as `hold` says from now on. A
    /// size change open, or a plan out that may open one, finishes as it
    /// began: `hold` is in force from the first drain that finds neither. A
    /// growth sized and refused is open until it begins or is not needed, so
    /// a caller that goes back to [`GrowthHold::ThroughSwap`] permits it.
    pub fn hold_growth(&mut self, hold: GrowthHold) {
        self.growth_spread.next_hold = hold;
        self.settle_growth_hold();
    }

    /// The hold in force: the last one [`hold_growth`](Self::hold_growth)
    /// asked for, unless something open began under another.
    pub fn growth_hold(&self) -> GrowthHold {
        self.growth_spread.hold
    }

    /// Between drains, and as one starts: the hold asked for comes into force
    /// once nothing open began under the old one.
    pub(super) fn settle_growth_hold(&mut self) {
        if !self.size_change_open() && !self.plan_out() {
            self.growth_spread.hold = self.growth_spread.next_hold;
        }
    }

    /// Whether a sized growth may begin, until said otherwise: permitted by
    /// default. A caller that weighs each growth refuses standing, reads
    /// [`sized_growths`](Self::sized_growths) after a drain, and permits the
    /// next drain to begin them. One answer covers every pool sized, since
    /// one ask can grow both. Under [`GrowthHold::ThroughSwap`] a growth never
    /// asks.
    pub fn permit_growth(&mut self, permitted: bool) {
        self.growth_spread.refused = !permitted;
        self.growth_spread.permits_sized = false;
    }

    /// Permit the growths sized now, and none after them: once they begin, or
    /// drop for a demand they no longer cover, growth is refused again. For a
    /// caller that weighed these sizes, since the drain that drops one may
    /// size and begin another. Refuses with none sized.
    pub fn permit_sized_growths(&mut self) {
        let spread = &mut self.growth_spread;
        spread.refused = spread.sized.lightmap.is_none() && spread.sized.mask.is_none();
        spread.permits_sized = true;
    }

    /// The growths the caller weighed began or dropped.
    fn spend_sized_permit(&mut self) {
        let spread = &mut self.growth_spread;
        spread.refused |= std::mem::take(&mut spread.permits_sized);
    }

    /// Each pool's growth sized and not begun.
    /// [`DrainPlan::awaiting_swap`](super::DrainPlan::awaiting_swap) says
    /// whether a pair of the last drain still needs it.
    pub fn sized_growths(&self) -> PerPool<Option<PoolGrowth>> {
        PerPool::from_fn(|kind| self.growth_spread.sized[kind].map(|sized| sized.growth))
    }

    /// Whether a pool's size change is sized or begun, and not yet swapped.
    /// While it is, the level asks for no chain and runs no repack.
    pub fn size_change_open(&self) -> bool {
        self.growth_pending()
            || self.resize.shrink.is_some()
            || self.growth_spread.sized.lightmap.is_some()
            || self.growth_spread.sized.mask.is_some()
    }

    /// Whether a growth is sized and its caller makes it wait, with nothing
    /// holding the level: its pairs are misses for as long as that lasts.
    pub fn growth_waits(&self) -> bool {
        let sized = &self.growth_spread.sized;
        self.growth_spread.refused
            && (sized.lightmap.is_some() || sized.mask.is_some())
            && !self.level_held()
    }

    /// Whether a growth is sized first and begun apart.
    pub(super) fn sizes_growth_apart(&self) -> bool {
        self.growth_spread.on && self.growth_spread.hold != GrowthHold::ThroughSwap
    }

    /// Whether resizes copy with the level unheld.
    pub(super) fn grows_unheld(&self) -> bool {
        self.growth_spread.on && self.growth_spread.hold == GrowthHold::WhilePlanning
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
            self.journal.push(JournalOp::ShelveLayers { kind });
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
            let texels = self.plan_state.demand_texels[kind];
            let pool = &self.pools[kind];
            let layer = u64::from(pool.edge()) * u64::from(pool.edge());
            let margin = LIGHTMAP_POOL_MARGIN;
            let to_texels = match growth.to_layers >= pool.all_resident_layers {
                true => u64::MAX,
                false => texels * u64::from(margin.numerator) / u64::from(margin.denominator),
            };
            self.growth_spread.sized[kind] = Some(SizedGrowth {
                growth,
                from_texels: (texels + 1).saturating_sub(layer),
                to_texels,
            });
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
        if self.growth_spread.refused || self.repack_copies_out() {
            return;
        }
        let mut begun = false;
        for kind in PoolKind::ALL {
            let Some(sized) = self.growth_spread.sized[kind].take() else {
                continue;
            };
            self.start_growth(kind, sized.growth, false);
            self.pools[kind].texture_allocations += 1;
            self.journal.push(JournalOp::BeginSized { kind, sized });
            begun = true;
        }
        if begun {
            self.spend_sized_permit();
        }
    }

    /// Whether a repack has a copy to record or to land: no generation is
    /// asked for behind it. Where slices land in their own drain, a slice
    /// this drain recorded is down before anything a later one asks for.
    pub(super) fn repack_copies_out(&self) -> bool {
        let repacks = PoolKind::ALL.iter().any(|&kind| {
            let plan = &self.plan.pools[kind];
            plan.repack.is_some() || !plan.copies.is_empty()
        });
        self.scratch.spread_due
            || self.repack_spreading()
            || self.landing_hold.slices_out()
            || (self.landing_hold.later && repacks)
    }

    /// The drain's targets are applied: every sized growth drops once one of
    /// them no longer fits its pool's demand. Both, since one plan sized both,
    /// and while one waits no ask sizes the other anew.
    pub(super) fn check_sized_growths(&mut self) {
        let outgrown = PoolKind::ALL.iter().any(|&kind| {
            let texels = self.plan_state.demand_texels[kind];
            self.growth_spread.sized[kind]
                .is_some_and(|sized| texels < sized.from_texels || texels > sized.to_texels)
        });
        if outgrown {
            self.drop_sized_growths();
        }
    }

    /// The drain's pairs and room are settled: a size no mandatory or visible
    /// item is short of room for drops, so it holds back no repack or resize.
    pub(super) fn drop_unneeded_growths(&mut self) {
        if PoolKind::ALL
            .iter()
            .all(|&kind| self.pools[kind].roomless.is_empty())
        {
            self.drop_sized_growths();
        }
    }

    pub(super) fn drop_sized_growths(&mut self) {
        let mut dropped = false;
        for kind in PoolKind::ALL {
            if let Some(sized) = self.growth_spread.sized[kind].take() {
                self.journal.push(JournalOp::DropSized { kind, sized });
                dropped = true;
            }
        }
        if dropped {
            self.spend_sized_permit();
        }
    }

    /// Undo of [`JournalOp::SizeGrowth`].
    pub(super) fn unsize_growth(&mut self, kind: PoolKind) {
        self.growth_spread.sized[kind] = None;
        self.plan.pools[kind].growth_sized = None;
    }

    /// Undo of [`JournalOp::DropSized`].
    pub(super) fn restore_sized(&mut self, kind: PoolKind, sized: SizedGrowth) {
        self.growth_spread.sized[kind] = Some(sized);
    }

    /// Undo of [`JournalOp::BeginSized`]: sized again, and asked for by none.
    pub(super) fn unbegin_sized(&mut self, kind: PoolKind, sized: SizedGrowth) {
        self.withdraw_growth(kind);
        self.pools[kind].texture_allocations -= 1;
        self.growth_spread.sized[kind] = Some(sized);
    }
}
