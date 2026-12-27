// `SpriteDrawParams` packing and the shimmer classification it carries.
// See: context/lib/rendering_pipeline.md §7.4

use postretro_level_format::prm::PrmSlots;

use super::SPRITE_DRAW_PARAMS_SIZE;

/// GPU-free shimmer classification: whether the collection's cutout sprites
/// glint. A normal map is the sole opt-in; a specular mask alone cannot create a
/// moving highlight.
pub(super) fn sprite_shimmer_flag(slot_mask: PrmSlots) -> f32 {
    if slot_mask.contains(PrmSlots::NORMAL) {
        1.0
    } else {
        0.0
    }
}

/// Pack `SpriteDrawParams` bytes for a (spec_intensity, spec_exponent,
/// slot_mask) tuple. The last four bytes stay zero.
pub(super) fn build_draw_params(
    spec_intensity: f32,
    spec_exponent: f32,
    slot_mask: PrmSlots,
) -> [u8; SPRITE_DRAW_PARAMS_SIZE] {
    let mut bytes = [0u8; SPRITE_DRAW_PARAMS_SIZE];
    bytes[0..4].copy_from_slice(&spec_intensity.to_ne_bytes());
    bytes[4..8].copy_from_slice(&spec_exponent.to_ne_bytes());
    bytes[8..12].copy_from_slice(&sprite_shimmer_flag(slot_mask).to_ne_bytes());
    bytes
}
