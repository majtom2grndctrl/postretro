//! The volume textures no pool holds: the SDF atlas and the billboards' direct
//! scatter pair.

use super::{LevelLoad, product, storage_bytes};
use crate::sdf_atlas::SdfAtlasSection;

const RGBA16F_TEXEL_BYTES: u64 = 8;
/// Voxels a stored brick adds on each axis, one either side, so trilinear
/// samples stay inside it.
const SDF_BRICK_APRON: u32 = 2;

/// The brick atlas in R16F, with one coarse distance and one top-level slot for
/// each brick cell. 0 for a grid with no cells, the compiler's "no atlas".
pub(super) fn sdf_atlas_bytes(section: &SdfAtlasSection) -> u64 {
    if section.grid_dims.contains(&0) {
        return 0;
    }
    let stored_edge = section
        .brick_size_voxels
        .max(1)
        .saturating_add(SDF_BRICK_APRON);
    let voxels = product(
        section
            .atlas_bricks_per_axis
            .map(|bricks| bricks.max(1).saturating_mul(stored_edge)),
    );
    let cells = product(section.grid_dims);
    voxels
        .saturating_mul(2)
        .saturating_add(cells.saturating_mul(4 + 4))
}

/// The base volume, and a composed one of the same size with its delta tables
/// where the level's scatter animates.
pub(super) fn scatter_bytes(level: &LevelLoad<'_>) -> u64 {
    let Some(base) = level.billboard_scatter else {
        return 0;
    };
    let volume = product(base.grid_dimensions).saturating_mul(RGBA16F_TEXEL_BYTES);
    let Some(delta) = level.animated_billboard_scatter else {
        return volume;
    };
    let words = |count: usize| count as u64 * 4;
    let tables = storage_bytes(delta.delta_rgba.len() as u64 * 2, 4)
        + storage_bytes(words(delta.affinity_offsets.len()), 8)
        + storage_bytes(words(delta.affinity_lights.len()), 4)
        + storage_bytes(words(delta.animation_descriptor_indices.len()), 4);
    volume.saturating_mul(2).saturating_add(tables)
}
