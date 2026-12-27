//! How many slots, layers and bytes the streamed SH pools take from a bound.
//! One source, so the compiler prices the pool the renderer allocates.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use std::collections::BTreeMap;

use crate::cluster_directory::{ClusterResourceRecord, ShMandatoryBoundEntry};
use crate::lightmap::RUNTIME_MAX_TEXTURE_ARRAY_LAYERS;
use crate::sh_pool_cost::sh_sparse_capacity_bytes;

mod shape;
mod sparse;

pub use shape::{
    AtlasShape, DENSE_FRAGMENTATION_HEADROOM_DENOMINATOR, DENSE_FRAGMENTATION_HEADROOM_NUMERATOR,
    PHYSICAL_TILE_DIMENSION,
};
pub use sparse::{
    ShSparseFamily, ShSparsePlan, ShSparseRows, reserved_tile_f16, sparse_device_limits,
    with_sentinel,
};

/// Over the bound, dense and sparse alike: first-fit's address high-water runs
/// above what is live.
const POOL_HEADROOM_PERCENT: u64 = 25;

/// The device limits a pool's size reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShPoolLimits {
    pub max_texture_dimension_2d: u32,
    pub max_texture_array_layers: u32,
    pub max_buffer_size: u64,
    pub max_storage_buffer_binding_size: u64,
}

impl ShPoolLimits {
    /// What the engine requests of every hardware device and refuses to start
    /// without. No session raises them, so a size worked out from them is
    /// exact there. A software adapter may grant less storage binding: its
    /// pools read the granted limit, and may come out smaller.
    pub const ENGINE: Self = Self {
        max_texture_dimension_2d: 8192,
        max_texture_array_layers: RUNTIME_MAX_TEXTURE_ARRAY_LAYERS,
        max_buffer_size: 2 * 1024 * 1024 * 1024 - 8,
        max_storage_buffer_binding_size: 2 * 1024 * 1024 * 1024 - 8,
    };

    /// Refuses a storage buffer of `bytes`, naming `resource`.
    pub fn check_storage(&self, bytes: u64, resource: &'static str) -> Result<(), ShPoolSizeError> {
        if bytes > self.max_buffer_size || bytes > self.max_storage_buffer_binding_size {
            return Err(ShPoolSizeError::Device { reason: resource });
        }
        Ok(())
    }
}

/// Why no pool can be sized. The renderer reports each as its residency error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ShPoolSizeError {
    #[error("streamed SH pool size overflows")]
    Overflow,
    #[error("the SH bound leaves out the id-{section_id} family")]
    MissingFamily { section_id: u32 },
    #[error("the SH bound names an id-{section_id} family the level does not stream")]
    ExtraFamily { section_id: u32 },
    #[error("the device cannot hold the streamed SH pool: {reason}")]
    Device { reason: &'static str },
    #[error("{reason}")]
    Malformed { reason: &'static str },
}

/// Worst mandatory demand, in id 49's units: whole-map or one seam window's.
/// Sparse capacity is two-dimensional, so each family keeps both of its
/// figures.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShPoolBound {
    pub dense_slots: u32,
    /// `(worst_entries, worst_tile_f16)`, keyed by section id.
    pub sparse: BTreeMap<u32, (u32, u32)>,
}

impl ShPoolBound {
    /// `entry` keyed by section id. `None` when a family names no row of the
    /// level's id-49 `resources`.
    pub fn from_entry(
        entry: &ShMandatoryBoundEntry,
        resources: &[ClusterResourceRecord],
    ) -> Option<Self> {
        let sparse = entry
            .families
            .iter()
            .map(|family| {
                let resource = resources.get(family.resource_index as usize)?;
                Some((
                    resource.section_id,
                    (family.worst_entries, family.worst_tile_f16),
                ))
            })
            .collect::<Option<_>>()?;
        Some(Self {
            dense_slots: entry.worst_dense_slots,
            sparse,
        })
    }
}

/// The level a pool is sized for: the most each family can hold, and what a
/// dense slot costs across the level's atlases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShPoolMap {
    /// Every stored tile, resident once.
    pub dense_slots: u32,
    /// [`crate::sh_pool_cost::sh_dense_slot_bytes`] of the level.
    pub slot_bytes: u64,
    pub families: Vec<ShSparseFamily>,
}

/// Which layer size a pool's dense atlases take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShPoolLayers {
    /// A level's first pool picks its own.
    First,
    /// A resize keeps the session's, adding or dropping whole layers.
    Session(AtlasShape),
}

/// One pool: what was asked of the dense atlas, the shape that holds it, and
/// each sparse family's capacity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShPoolPlan {
    /// The bound with its headroom, before the last layer's padding.
    pub dense_slots: u32,
    pub shape: AtlasShape,
    pub dense_bytes: u64,
    pub sparse: BTreeMap<u32, ShSparsePlan>,
}

impl ShPoolPlan {
    /// Every family's bytes, the last dense layer's padding included.
    pub fn bytes(&self) -> Result<u64, ShPoolSizeError> {
        self.sparse
            .values()
            .try_fold(self.dense_bytes, |total, plan| {
                total
                    .checked_add(plan.bytes())
                    .ok_or(ShPoolSizeError::Overflow)
            })
    }
}

impl ShSparsePlan {
    pub fn bytes(&self) -> u64 {
        let (entries, tiles) = self.capacity;
        sh_sparse_capacity_bytes(entries, tiles)
    }
}

/// Sizes a pool from `bound`: the bound plus headroom, capped at the whole map
/// and clamped to the device. Headroom never fails a pool: only a bound itself
/// past the device does. Dense takes at least one slot, so an all-invalid map
/// keeps the sampler contract's bound texture.
///
/// A dense pool that holds the map takes every family whole, because a level
/// holding the map in every family stops evicting. A family past the device
/// stays at its clamped size instead. The level then keeps evicting, and growth
/// refuses by name if it must, rather than failing a load its bound would pass.
pub fn plan_sh_pool(
    map: &ShPoolMap,
    bound: &ShPoolBound,
    layers: ShPoolLayers,
    limits: &ShPoolLimits,
) -> Result<ShPoolPlan, ShPoolSizeError> {
    let mut sparse = sparse::plan_families(&map.families, &bound.sparse, limits)?;
    let slot_limit = match layers {
        ShPoolLayers::First => AtlasShape::device_slot_limit(limits),
        ShPoolLayers::Session(session) => session
            .tiles_per_layer
            .saturating_mul(limits.max_texture_array_layers),
    };
    let dense_slots = with_headroom_capped(bound.dense_slots, map.dense_slots)
        .min(slot_limit)
        .max(bound.dense_slots.min(map.dense_slots))
        .max(1);
    let shape = match layers {
        ShPoolLayers::First => AtlasShape::for_slots(dense_slots, map.dense_slots, limits)?,
        ShPoolLayers::Session(session) => session.with_slots(dense_slots, limits)?,
    };
    if shape.slots >= map.dense_slots {
        for plan in sparse.values_mut() {
            plan.take_whole_if_it_fits(limits);
        }
    }
    sparse.values().try_for_each(|plan| plan.validate(limits))?;
    let dense_bytes = u64::from(shape.slots)
        .checked_mul(map.slot_bytes)
        .ok_or(ShPoolSizeError::Overflow)?;
    Ok(ShPoolPlan {
        dense_slots,
        shape,
        dense_bytes,
        sparse,
    })
}

fn with_headroom_capped(units: u32, whole: u32) -> u32 {
    let padded = (u64::from(units) * (100 + POOL_HEADROOM_PERCENT)).div_ceil(100);
    padded.min(u64::from(whole)) as u32
}

/// Cells of a sparse family's affinity grid, one row each.
pub fn affinity_cell_count(dimensions: [u32; 3]) -> Result<u32, ShPoolSizeError> {
    dimensions
        .into_iter()
        .try_fold(1_u32, |count, dimension| count.checked_mul(dimension))
        .ok_or(ShPoolSizeError::Overflow)
}

#[cfg(test)]
mod tests;
