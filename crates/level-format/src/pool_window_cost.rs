//! What a seam window's bound costs in the pools the runtime allocates for it.
//! The sizes come from the runtime's own sizing, so a printed price is never
//! below the allocation.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Pool size)

use crate::lightmap::{LIGHTMAP_POOL_LAYER_EDGE, LightmapBlockIndex};
use crate::lightmap_pool::{
    PerPool, PoolDemand, PoolKind, first_generation_layers, pool_layer_bytes, streamed_pool_bytes,
};
use crate::sh_pool_size::{
    ShPoolBound, ShPoolLayers, ShPoolLimits, ShPoolMap, ShPoolPlan, ShPoolSizeError, plan_sh_pool,
};
use crate::shadowmask_atlas::ShadowmaskBlockIndex;

/// One window's worst mandatory demand, compiled per level side.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PoolWindow {
    pub sh: ShPoolBound,
    /// Pool layers, as id 58 counts them.
    pub lightmap: PerPool<u32>,
}

/// The pools of a level a window can resize. A family the level does not
/// stream is `None`: it never resizes, and its whole-load bytes count instead
/// ([`crate::level_load_cost`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowedPools {
    pub sh: Option<WindowedShPool>,
    pub lightmap: Option<WindowedLightmapPools>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowedShPool {
    pub map: ShPoolMap,
    /// The bound the level's own pool was sized from. Its layer size is the
    /// one a shrink keeps.
    pub whole_map: ShPoolBound,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowedLightmapPools {
    /// Layers holding every block at once.
    pub all_resident: PerPool<u32>,
    pub layer_bytes: PerPool<u64>,
}

impl WindowedLightmapPools {
    /// `None` when a block does not fit a layer or the irradiance format has no
    /// pool: a level the runtime does not stream either.
    pub fn of_indices(
        lightmap: &LightmapBlockIndex,
        shadowmask: Option<&ShadowmaskBlockIndex>,
    ) -> Option<Self> {
        Some(Self {
            all_resident: PoolDemand::of_indices(lightmap, shadowmask)
                .all_resident(LIGHTMAP_POOL_LAYER_EDGE)?,
            layer_bytes: pool_layer_bytes(&lightmap.header)?,
        })
    }

    /// The layers each pool takes for a compiled `bound`: a first generation's,
    /// and what a planned resize to that bound goes to.
    pub fn layers_at(&self, bound: PerPool<u32>) -> PerPool<u32> {
        PerPool::from_fn(|kind: PoolKind| {
            first_generation_layers(bound[kind], self.all_resident[kind], self.layer_bytes[kind])
        })
    }

    fn bytes_at(&self, bound: PerPool<u32>) -> PerPool<u64> {
        let layers = self.layers_at(bound);
        PerPool::from_fn(|kind| streamed_pool_bytes(layers[kind], self.layer_bytes[kind]))
    }
}

/// One role's pools. A family the level does not stream is 0.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowRoleBytes {
    pub sh: u64,
    pub lightmap: PerPool<u64>,
}

impl WindowRoleBytes {
    pub fn total(&self) -> u64 {
        self.sh + self.lightmap.total()
    }
}

/// A window's price in both roles its level can take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowCost {
    /// The level is being left: its live pool shrinks to the window.
    pub shrink: WindowRoleBytes,
    /// The level is being entered: its first pool is sized for the window.
    pub first_pool: WindowRoleBytes,
}

impl WindowCost {
    /// What the runtime allocates at most, whichever side of the seam the
    /// level is on.
    pub fn larger(&self) -> WindowRoleBytes {
        if self.shrink.total() > self.first_pool.total() {
            self.shrink
        } else {
            self.first_pool
        }
    }
}

/// Prices `window` over `pools` on any device the engine runs on: every device
/// is asked for the same limits.
pub fn price_pool_window(
    pools: &WindowedPools,
    window: &PoolWindow,
) -> Result<WindowCost, ShPoolSizeError> {
    let lightmap = pools
        .lightmap
        .map(|pools| pools.bytes_at(window.lightmap))
        .unwrap_or_default();
    let (shrink, first_pool) = match &pools.sh {
        Some(sh) => {
            let plan = |bound: &ShPoolBound, layers| -> Result<ShPoolPlan, ShPoolSizeError> {
                plan_sh_pool(&sh.map, bound, layers, &ShPoolLimits::ENGINE)
            };
            let session = plan(&sh.whole_map, ShPoolLayers::First)?.shape;
            (
                plan(&window.sh, ShPoolLayers::Session(session))?.bytes()?,
                plan(&window.sh, ShPoolLayers::First)?.bytes()?,
            )
        }
        None => (0, 0),
    };
    Ok(WindowCost {
        shrink: WindowRoleBytes {
            sh: shrink,
            lightmap,
        },
        first_pool: WindowRoleBytes {
            sh: first_pool,
            lightmap,
        },
    })
}

#[cfg(test)]
#[path = "pool_window_cost_tests.rs"]
mod tests;
