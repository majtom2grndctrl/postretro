// `SpriteDrawParams` packing and the shimmer classification it carries.
// See: context/lib/rendering_pipeline.md §7.4

use postretro_level_format::prm::PrmSlots;

use super::SPRITE_DRAW_PARAMS_SIZE;

/// GPU-free shimmer classification. A normal map is the sole opt-in; a
/// specular mask alone cannot create a moving highlight.
pub(super) fn sprite_shimmer_flag(slot_mask: PrmSlots) -> f32 {
    if slot_mask.contains(PrmSlots::NORMAL) {
        1.0
    } else {
        0.0
    }
}

/// Pack `SpriteDrawParams` bytes for a
/// (frame_count, spec_intensity, lifetime, emissive, spec_exponent, slot_mask)
/// tuple.
pub(super) fn build_draw_params(
    frame_count: u32,
    spec_intensity: f32,
    lifetime: f32,
    emissive: f32,
    spec_exponent: f32,
    slot_mask: PrmSlots,
) -> [u8; SPRITE_DRAW_PARAMS_SIZE] {
    let mut bytes = [0u8; SPRITE_DRAW_PARAMS_SIZE];
    // params.x = bitcast<f32>(frame_count)
    bytes[0..4].copy_from_slice(&frame_count.to_ne_bytes());
    bytes[4..8].copy_from_slice(&spec_intensity.to_ne_bytes());
    bytes[8..12].copy_from_slice(&lifetime.to_ne_bytes());
    bytes[12..16].copy_from_slice(&emissive.to_ne_bytes());
    // params2.x = shimmer classification; params2.y = static-spec exponent.
    bytes[16..20].copy_from_slice(&sprite_shimmer_flag(slot_mask).to_ne_bytes());
    bytes[20..24].copy_from_slice(&spec_exponent.to_ne_bytes());
    bytes
}
