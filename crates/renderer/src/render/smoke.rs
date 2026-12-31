// Billboard sprite rendering pass: camera-facing quads for particles and
// projectile bodies, expanded in the vertex shader from a storage buffer of
// per-sprite instance data. Lit by SH ambient, baked direct
// scatter and runtime lights. Additive sprites scatter direct light forward,
// test depth and write none; cutout ones cut at half alpha, write it, and glint
// where they ship a normal map.
//
// See: context/lib/rendering_pipeline.md §7.4

mod array_plan;
mod asset;
mod baked;
mod bindings;
mod draw;
mod draw_params;
mod grid;
mod level_collections;
mod pass;
mod registration;
#[cfg(test)]
mod tests;
mod upload;

use postretro_level_format::prm::PrmSlots;

use asset::{SpriteAssetCache, SpriteAssetResources};
pub(super) use bindings::{
    align_up_to_dynamic_offset, build_instance_bind_group,
    sprite_instance_bind_group_layout_entries,
};
// Outside the pass only the debug-build binding budgets read it.
#[cfg(debug_assertions)]
pub(super) use bindings::sprite_sheet_bind_group_layout_entries;
pub(crate) use level_collections::{SmokeLevelCollections, SpriteSheet};
#[cfg(test)]
pub(super) use pass::BILLBOARD_SHADER_SOURCE;
pub use pass::SmokePass;
pub(crate) use registration::SmokeRegistrar;
pub(super) use registration::SpriteCollectionAssetSource;
pub use registration::{
    LoadedSpriteArt, SpriteCollectionLoad, SpriteCollectionRegistration,
    sprite_specular_exponent_is_valid,
};
pub(super) use upload::CollectionPlacement;
pub use upload::SpriteCollectionDraw;

/// Byte size of `SpriteDrawParams` in `billboard.wgsl`: four `f32`s.
pub const SPRITE_DRAW_PARAMS_SIZE: usize = 16;
