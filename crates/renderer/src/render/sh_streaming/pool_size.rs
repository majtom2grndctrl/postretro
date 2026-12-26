//! Sizes the streamed SH pools once at load from the stored mandatory bound.
//! The sizing rule is `level-format`'s, so the compiler prices the same pool.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use postretro_level_format::sh_pool_cost::{ShDenseSlotTextures, sh_dense_slot_bytes};
use postretro_level_format::sh_pool_size::{
    ShPoolBound, ShPoolLayers, ShPoolMap, ShSparseRows, plan_sh_pool,
};
use postretro_level_loader::{
    ShStreamBaseMetadata, ShStreamSourceMetadata, ShStreamSparseMetadata,
};

use super::gpu::sh_pool_limits;
use super::{ShResidencyDrainError, SparseCapacities};

mod validation;

use validation::validate_fixed_storage_bindings;

/// The most a pool may ever hold: the level's unique union. Dense reads it in
/// whole layers, as `AtlasShape` allocates them. Growth clamps to it as load
/// does, so the safety net cannot outgrow the map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WholeMapCap {
    pub(crate) dense_slots: u32,
    pub(crate) sparse: SparseCapacities,
}

#[cfg(test)]
impl WholeMapCap {
    /// For fixtures whose pools are not sized from their own map, so a proof
    /// about device limits never reads the cap instead.
    pub(crate) fn uncapped() -> Self {
        Self {
            dense_slots: u32::MAX,
            sparse: [27, 41, 45]
                .map(|section_id| (section_id, (u32::MAX, u32::MAX)))
                .into(),
        }
    }
}

/// Finalized initial capacities before the GPU owner chooses atlas geometry.
/// `AtlasShape::for_slots` may add final-layer padding to `dense_slots`;
/// `pool_bytes` already charges it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InitialPool {
    pub(crate) dense_slots: u32,
    pub(crate) sparse_capacities: SparseCapacities,
    pub(crate) whole_map: WholeMapCap,
    pub(crate) pool_bytes: u64,
    /// What a later resize sizes the level's pools against.
    pub(crate) map: ShPoolMap,
}

/// Plans the first and only intended pool generation, without creating GPU
/// objects: [`plan_sh_pool`] at `bound`, once the level's fixed storage
/// bindings are known to fit the device.
pub(crate) fn plan_initial_pool(
    base: &ShStreamBaseMetadata,
    sources: &ShStreamSourceMetadata,
    direct_compose: bool,
    bound: &ShPoolBound,
    whole_dense_slots: u32,
    limits: &wgpu::Limits,
) -> Result<InitialPool, ShResidencyDrainError> {
    if direct_compose && sources.direct.is_none() {
        return Err(ShResidencyDrainError::GpuCapacity {
            reason: "streamed direct compose has no id-35 base atlas",
        });
    }

    let limits = sh_pool_limits(limits);
    validate_fixed_storage_bindings(base, sources, &limits)?;
    let map = sh_pool_map(base, sources, direct_compose, whole_dense_slots)?;
    let plan = plan_sh_pool(&map, bound, ShPoolLayers::First, &limits)?;

    Ok(InitialPool {
        dense_slots: plan.dense_slots,
        sparse_capacities: plan
            .sparse
            .iter()
            .map(|(&section_id, plan)| (section_id, plan.capacity))
            .collect(),
        whole_map: WholeMapCap {
            dense_slots: whole_dense_slots,
            sparse: plan
                .sparse
                .iter()
                .map(|(&section_id, plan)| (section_id, plan.whole))
                .collect(),
        },
        pool_bytes: plan.bytes()?,
        map,
    })
}

/// What a level's streamed pools are sized against.
pub(in crate::render) fn sh_pool_map(
    base: &ShStreamBaseMetadata,
    sources: &ShStreamSourceMetadata,
    direct_compose: bool,
    whole_dense_slots: u32,
) -> Result<ShPoolMap, ShResidencyDrainError> {
    Ok(ShPoolMap {
        dense_slots: whole_dense_slots,
        slot_bytes: dense_slot_bytes(base, sources, direct_compose)?,
        families: [
            (sources.indirect_delta.as_ref(), true),
            (sources.direct_delta.as_ref(), false),
            (sources.animated_direct_delta.as_ref(), true),
        ]
        .into_iter()
        .filter_map(|(source, binds_descriptors)| {
            Some(sparse_rows(source?, binds_descriptors).family())
        })
        .collect::<Result<_, _>>()?,
    })
}

fn dense_slot_bytes(
    base: &ShStreamBaseMetadata,
    sources: &ShStreamSourceMetadata,
    direct_compose: bool,
) -> Result<u64, ShResidencyDrainError> {
    sh_dense_slot_bytes(ShDenseSlotTextures {
        indirect_format: base.irradiance_format,
        direct_format: sources
            .direct
            .as_ref()
            .map(|direct| direct.irradiance_format),
        direct_compose,
        animated_direct_compose: sources.animated_direct_delta.is_some(),
    })
    .ok_or(ShResidencyDrainError::GpuCapacity {
        reason: "streamed SH metadata has an unsupported atlas format",
    })
}

fn sparse_rows(source: &ShStreamSparseMetadata, binds_descriptors: bool) -> ShSparseRows<'_> {
    ShSparseRows {
        section_id: source.section_id,
        affinity_dims: source.affinity_dims,
        tile_dimension: source.tile_dimension,
        valid_probe_masks: &source.valid_probe_masks,
        cell_levels: &source.cell_levels,
        affinity_offsets: &source.affinity_offsets,
        affinity_light_count: source.affinity_lights.len(),
        descriptor_indices: binds_descriptors.then_some(source.animation_descriptor_indices.len()),
    }
}

#[cfg(test)]
#[path = "pool_size/tests.rs"]
mod tests;
