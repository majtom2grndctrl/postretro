// Billboard sprite rendering pass: camera-facing quads for scripted
// `BillboardEmitterComponent` particles, expanded in the vertex shader from
// a storage buffer of per-sprite instance data. Lit by the full lighting
// stack (SH ambient + static multi-source specular via the chunk list +
// dynamic diffuse). Additive sprites test depth and write none; cutout ones
// cut at half alpha and write it.
//
// See: context/lib/rendering_pipeline.md §7.4

mod array_plan;
mod asset;
mod baked;
mod bindings;
mod draw;
mod draw_params;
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
pub use pass::SmokePass;
pub(crate) use registration::SmokeRegistrar;
pub(super) use registration::SpriteCollectionAssetSource;
pub use registration::{SpriteCollectionRegistration, sprite_specular_exponent_is_valid};
pub(super) use upload::CollectionPlacement;
pub use upload::SpriteCollectionDraw;

/// Byte size of `SpriteDrawParams` (two `vec4<f32>` values = 32 B).
///
/// The first `vec4` remains byte-for-byte compatible with the former layout;
/// `params2` starts at byte 16.
pub const SPRITE_DRAW_PARAMS_SIZE: usize = 32;
