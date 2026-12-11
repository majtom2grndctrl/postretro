// The glossy floor layer's blur at the march's hit: the scene-colour chain level a hit reads, the GPU-free reference for `glossy_floor_blur.wgsl`.
// See: context/lib/rendering_pipeline.md §7.3a (Glossy world faces, Floors; IP rules)

use bytemuck::{Pod, Zeroable};
use postretro_level_format::reflection_probes::{
    reflection_probe_exponent_mip, reflection_probe_mip0_texel_angle,
};

// `glossy_floor_blur.wgsl` mirrors each function and constant below statement
// for statement; `render/glossy_floor_march_tests.rs` pins them.
//
// IP rule (owner review to change, rendering_pipeline.md §7.3a IP rules): the
// level reads the texel's exponent, the minimum blur (inside the probe term's
// exponent → mip function, with the section's α₀ and mip count), the hit
// length and the hit's view depth alone, with the camera's focal length and
// the chain's scale. Never s, the distance tile, a capture-shadow flag, probe
// colour or the hit's confidence: it never widens, renormalises or fills where
// the probe term is withheld.

/// The probe term's blur the floor blur matches: the section's α₀ (from its
/// tile dimension) and its colour mip count, the minimum blur and the last
/// mip clamping the exponent → mip function as they clamp the probe term's.
/// Constants of the level's id 54, filled into the march's uniform at
/// install; never a probe's colour, distance or capture-shadow quantity.
/// `glossy_floor_blur.wgsl`'s `GlossyFloorTermBlur` member for member.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct GlossyFloorTermBlur {
    pub mip0_texel_angle: f32,
    pub colour_mip_count: u32,
}

impl GlossyFloorTermBlur {
    /// The term blur of an authored chain of `tile_dimension` tiles carrying
    /// `colour_mip_count` colour mips.
    pub fn of_section(tile_dimension: u32, colour_mip_count: u32) -> Self {
        Self {
            mip0_texel_angle: reflection_probe_mip0_texel_angle(tile_dimension),
            colour_mip_count,
        }
    }

    /// The term blur of the world-face class whose `tile_dimension` tiles
    /// carry `colour_mip_count` mips from the authored chain's mip
    /// `first_mip` down: the authored chain's α₀ and length, which the probe
    /// term selects against ([`crate::reflection_probe_mips::reflection_probe_mips`]).
    pub fn of_class(tile_dimension: u32, colour_mip_count: u32, first_mip: u32) -> Self {
        Self::of_section(tile_dimension << first_mip, colour_mip_count + first_mip)
    }
}

/// The widest cone half-angle a hit's footprint takes, radians (about 86°):
/// keeps its tangent finite and positive at the probe chain's last mip
/// (90°). Every texel that reflects (exponent above the sharpness floor,
/// half-width under 48°) lies below it.
pub const GLOSSY_FLOOR_WIDEST_HALF_ANGLE: f32 = 1.5;

/// The nearest hit view depth the footprint divides by, metres: a hit is
/// in front of the near plane, so this only keeps the division finite.
pub const GLOSSY_FLOOR_NEAREST_DEPTH: f32 = 1.0e-3;

/// The cone half-angle a texel of `exponent` blurs its hit by: the probe
/// term's blur at that exponent (`reflection_probe_term_half_width` over the
/// section's chain, its minimum blur included), capped at
/// [`GLOSSY_FLOOR_WIDEST_HALF_ANGLE`].
pub fn glossy_floor_blur_half_angle(exponent: f32, term: GlossyFloorTermBlur) -> f32 {
    (term.mip0_texel_angle
        * reflection_probe_exponent_mip(exponent, term.mip0_texel_angle, term.colour_mip_count)
            .exp2())
    .min(GLOSSY_FLOOR_WIDEST_HALF_ANGLE)
}

/// The scene-colour chain level a hit reads, fractional: the footprint of a
/// cone of the texel's blur half-angle ([`glossy_floor_blur_half_angle`] at
/// `term`)
/// over `hit_length` metres of the reflected ray, projected to the screen at
/// the hit's view depth `hit_depth`, so the blur widens with hit length as the
/// probe term's angular blur does. `focal` is scene pixels per unit of
/// tangent at depth 1 (the projection's y scale × half the scene height),
/// `chain_scale` the chain's level-0 texels per scene pixel, `levels` its
/// level count. A level's texel spans the footprint's full width at half
/// maximum (twice the half-width), clamped to the chain.
pub fn glossy_floor_blur_level(
    exponent: f32,
    term: GlossyFloorTermBlur,
    hit_length: f32,
    hit_depth: f32,
    focal: f32,
    chain_scale: f32,
    levels: u32,
) -> f32 {
    let half_width = glossy_floor_blur_half_angle(exponent, term).tan() * hit_length * focal
        / hit_depth.max(GLOSSY_FLOOR_NEAREST_DEPTH);
    // WGSL `clamp(e, low, high)` = min(max(e, low), high); log2(0) is −∞.
    (2.0 * half_width * chain_scale)
        .log2()
        .max(0.0)
        .min(levels.saturating_sub(1) as f32)
}

#[cfg(test)]
#[path = "glossy_floor_blur_tests.rs"]
mod tests;
