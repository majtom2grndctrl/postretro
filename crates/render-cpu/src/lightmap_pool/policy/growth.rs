// Growth sizing: the layers a drain's first growth reserves for the targeted demand.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use postretro_level_format::lightmap_pool::{LIGHTMAP_POOL_MARGIN, PoolKind};

use super::LightmapPoolModel;

/// The pool sizing policy's identity, recorded by measurement files so a
/// paired comparison never spans two policies. Change this string whenever
/// any lightmap pool sizing rule changes: `LIGHTMAP_POOL_MARGIN`, the
/// first-generation rule with its `FIRST_GENERATION_FLOOR_BYTES` and its
/// cap, the all-resident clamp in `growth_reserve_layers`, or the at-need
/// extension in `pair.rs`. A record written under another string then reads
/// as a different policy instead of a silent mismatch.
pub const POOL_POLICY_IDENTITY: &str = concat!(
    "bound-sized split pools, shared margin 5/4, ",
    "first generation floored at 96 MiB of each pool's layers and capped at all-resident × 5/4"
);

/// How a growth is sized. `PerDrain` sizes a growth to the drain's own
/// pairs, the rule `Demand` sizing replaced, kept so tests can show the
/// deferrals it caused.
#[cfg(test)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum GrowthSizing {
    #[default]
    Demand,
    /// Exactly the layers the drain's own pairs land in.
    PerDrain,
}

impl LightmapPoolModel {
    /// Layers `kind`'s first growth of a drain reserves, `needed` being one
    /// past the layer the growing half landed in.
    ///
    /// Sized to every mandatory and visible target, resident or not, rather
    /// than to the pairs this drain admitted: the shared drain budget admits
    /// a large demand over several drains, and a second growth while the
    /// first generation retires would defer the rest. The reserve is that
    /// demand's from-scratch pack times [`LIGHTMAP_POOL_MARGIN`], bounded by
    /// what the level needs all-resident and by the device limit, and never
    /// below `needed`: a fragmented pool can need more than the all-resident
    /// layers. `needed` never passes the device limit.
    ///
    /// A model whose chains run on the planning worker grows on the frame
    /// thread only after a jam (a retiring generation, or the device limit,
    /// cleared with demand unchanged): it takes the size the last chain that
    /// deferred the pairs returned, never below `needed`, and packs nothing.
    pub(super) fn growth_reserve_layers(&mut self, kind: PoolKind, needed: u32) -> u32 {
        #[cfg(test)]
        if self.growth_sizing == GrowthSizing::PerDrain {
            return needed;
        }
        if self.plan_state.off_thread {
            return self.plan_state.chain_size[kind].map_or(needed, |size| size.max(needed));
        }
        let pool = &self.pools[kind];
        let ceiling = pool.all_resident_layers.min(pool.max_layers);
        LIGHTMAP_POOL_MARGIN
            .of(self.targeted_demand_layers(kind))
            .min(ceiling)
            .max(needed)
    }

    /// Layers a from-scratch shelf pack of every mandatory and visible
    /// target's items in `kind`'s pool fills, in the shared packing order.
    /// On the planning worker the filter checks the cancel flag before each
    /// item read, and the pack before each index sorted and item placed; a
    /// dropped request's count is 0, and nothing reads it.
    pub(super) fn targeted_demand_layers(&mut self, kind: PoolKind) -> u32 {
        let mut demand = std::mem::take(&mut self.scratch.demand);
        demand.clear();
        let pool = &self.pools[kind];
        super::demand_pass::count_demand_work(1, pool.items().len());
        let mut cancelled = false;
        for &item in pool.items() {
            if self.cancelled_before_step() {
                cancelled = true;
                break;
            }
            if self.is_never_refused(kind.block_of(item)) {
                demand.push(pool.alloc_extent(item));
            }
        }
        let layers = if cancelled {
            0
        } else {
            self.pack_layers(kind, &demand).unwrap_or(0)
        };
        self.scratch.demand = demand;
        layers
    }

    /// `targeted_demand_layers` of both pools, for tests outside this crate that
    /// check a count against the model's own.
    #[cfg(any(test, feature = "test-support"))]
    pub fn targeted_layers(&mut self) -> postretro_level_format::lightmap_pool::PerPool<u32> {
        postretro_level_format::lightmap_pool::PerPool::from_fn(|kind| {
            self.targeted_demand_layers(kind)
        })
    }
}
