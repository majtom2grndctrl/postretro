//! Fade and ambient occlusion: the per-fragment terms that scale how much the
//! march shows.

use super::march::SurfaceDepthHit;
use super::{SURFACE_DEPTH_EPS, above};

/// Screen-space LOD (in base-mip texels per pixel, log2) at which the relief
/// starts fading toward flat.
///
/// Whole at 1.2 texels a pixel and flat by 2.8. Relief that small is one struck
/// texel chosen from several in the pixel, so it crawls as the camera moves. A
/// cutout fades later, on `CUTOUT_FADE_LOD_*`.
pub const SURFACE_DEPTH_FADE_LOD_START: f32 = 0.25;
/// LOD span over which the relief fades from full to flat.
pub const SURFACE_DEPTH_FADE_LOD_RANGE: f32 = 1.25;
/// Fraction of a material's fade distance spent ramping down. The ramp ends
/// exactly at `fade_distance_meters`, so the march is skipped beyond it.
pub const SURFACE_DEPTH_FADE_DISTANCE_FRACTION: f32 = 0.25;
/// How much a hit a full depth below the material's peak darkens the SH
/// indirect term.
///
/// Indirect only. SH probes sit at ~1 m spacing and know nothing of the
/// receiver's own geometry (`rendering_pipeline.md` §4), so cobblestone-scale
/// self-occlusion is a fact no other source owns — this is not double-counting
/// a light.
pub const SURFACE_DEPTH_AO_STRENGTH: f32 = 0.75;

/// Distance fade: 1 near, 0 at and beyond `fade_distance_meters`.
pub fn surface_depth_distance_fade(distance_meters: f32, fade_distance_meters: f32) -> f32 {
    if fade_distance_meters <= 0.0 {
        return 0.0;
    }
    let ramp = (fade_distance_meters * SURFACE_DEPTH_FADE_DISTANCE_FRACTION).max(SURFACE_DEPTH_EPS);
    ((fade_distance_meters - distance_meters) / ramp).clamp(0.0, 1.0)
}

/// Residency/LOD fade: 1 while base-mip texels are about a pixel wide or more,
/// 0 once several share a pixel.
///
/// `lod` is `log2` of the fragment's footprint measured in texels **of the
/// resident base mip**, so a streamed-out surface map (smaller dimensions at
/// its base level) fades out rather than popping.
pub fn surface_depth_lod_fade(lod: f32) -> f32 {
    (1.0 - (lod - SURFACE_DEPTH_FADE_LOD_START) / SURFACE_DEPTH_FADE_LOD_RANGE).clamp(0.0, 1.0)
}

/// `log2` of the fragment's footprint in base-mip texels.
pub fn surface_depth_lod(ddx_uv: [f32; 2], ddy_uv: [f32; 2], dims: [f32; 2]) -> f32 {
    let len = |d: [f32; 2]| ((d[0] * dims[0]).powi(2) + (d[1] * dims[1]).powi(2)).sqrt();
    len(ddx_uv).max(len(ddy_uv)).max(SURFACE_DEPTH_EPS).log2()
}

/// Combined fade. The shader multiplies the material's depth by this, so a
/// faded surface *flattens* toward the true plane — it never snaps between
/// marched and unmarched.
pub fn surface_depth_fade(distance_meters: f32, fade_distance_meters: f32, lod: f32) -> f32 {
    surface_depth_distance_fade(distance_meters, fade_distance_meters)
        .min(surface_depth_lod_fade(lod))
}

/// Ambient occlusion factor for the SH indirect term.
///
/// Measured from the material's PEAK raise, not the plane:
/// `ao_fraction = clamp(peak_raise − height / scale, 0, 1)`. Mortar between
/// raised stones darkens by its depth below the stone tops wherever the author
/// put the plane; an all-mid-gray map, or a texel at the peak, gets none. With
/// `peak_raise = 0` (a carve-only map) it is `(−h)/s`: depth below the plane.
///
/// The peak and the scale come from the hit: the quantized peak of the band
/// the march walked, and the clamped scale it resolved the height with (the
/// shader clamps before both). The hit's height and scale are both post-fade,
/// so their ratio is the raw texel value at every fade; the `fade` factor is
/// what makes the occlusion degrade with the relief instead of popping at the
/// fade boundary.
///
/// Takes the whole view-march result so a starved march's flat result cannot
/// be skipped: a starved hit is flat and never occludes (the shader's
/// `carved = false` gate). The shader's `surface_depth_indirect_ao`.
pub fn surface_depth_ambient_occlusion(hit: &SurfaceDepthHit, fade: f32) -> f32 {
    if hit.starved {
        return 1.0;
    }
    let scale = hit.depth_scale_meters;
    if !above(scale, SURFACE_DEPTH_EPS) {
        return 1.0;
    }
    let below_peak = (hit.peak_raise - hit.height_meters / scale).clamp(0.0, 1.0);
    1.0 - SURFACE_DEPTH_AO_STRENGTH * fade * below_peak
}
