// Fluid reflection probes: the CPU reference for `fluid_reflection.wgsl`'s
// probe term and layered composite and `fluid_reflection_ray.wgsl`'s gate and
// ray (search: `reflection_search`). The probe table, gate, per-vertex probe
// index and live lighting live beside it and are re-exported here.
// See: context/lib/rendering_pipeline.md §7.3a · context/lib/resource_management.md §5

use glam::{Vec2, Vec3, Vec4};
use postretro_level_format::octahedral::encode_unquantized_uv;
use postretro_level_format::reflection_probes::ReflectionProbeRecord;

use super::fog::fog_proximity;
use super::reflection_search::reflection_search;
use super::reflection_style::{FluidTexelAxes, reflection_point};
use crate::frame_uniforms::LightTermMask;
// The reference tests read these through `super::*`.
#[cfg(test)]
use crate::sh_compose::{AnimatedLightScaleDescriptor, animated_light_scale};
#[cfg(test)]
use postretro_level_format::environment_volumes::EnvironmentVolumeRecord;
#[cfg(test)]
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;
#[cfg(test)]
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_LIGHTS_PER_PROBE, REFLECTION_PROBE_LOBE_COUNT, ReflectionProbeClass,
    ReflectionProbeLightShare, ReflectionProbesSection, WATER_PROBE_CEILING,
    reflection_probe_lobe_weights,
};

pub use super::reflection_lights::{
    FLUID_PROBE_SUM_STRIDE, FLUID_PROBE_SUMS_BYTES, FLUID_PROBE_SUMS_WORKGROUP_WIDTH,
    FLUID_REFLECTION_CHANGE_CEILING, FluidReflectionLights, pack_probe_sums,
    reflection_light_change, reflection_light_present, reflection_light_share,
    reflection_light_value, reflection_probe_sums, reflection_probe_sums_workgroups,
    reflection_ratio, reflection_ratio_from_sums, reflection_ratio_from_up_sums,
    reflection_unpack_unorm10x3, world_probe_sums_bytes,
};
pub use super::reflection_probe_bindings::{fill_probe_indices, volume_has_bound_face};
#[cfg(test)]
use super::reflection_probe_gate::{
    FLUID_PROBE_MAX_TILE_DIMENSION, FLUID_PROBE_MIN_TILE_DIMENSION,
};
pub use super::reflection_probe_gate::{
    probe_class_layout_usable, probe_class_tiles_usable, usable_probe_section,
};
pub use super::reflection_probe_table::{
    FLUID_PROBE_LIGHT_STRIDE, FLUID_PROBE_SHARE_WORDS, FLUID_PROBE_STRIDE, FLUID_PROBE_TABLE_BYTES,
    FLUID_PROBE_TABLE_HEADER_BYTES, FluidProbeGpu, FluidProbeLightGpu, FluidProbeTableHeader,
    empty_probe_table, pack_unorm10x3, probe_class_first_mip, probe_table_bytes,
    probe_table_header, world_probe_table_bytes,
};

// The shader mirrors each reference function below, `reflection_fragment`
// inlined as `fs_main_reflecting`'s tail after the fog composite, and each
// constant but the packing-only ones; `render/fluid_surface_tests.rs` pins
// them.

/// Schlick base reflectance per unit of `surfaceReflectivity`: 1 is water's
/// 0.02, and [`FLUID_REFLECTIVITY_MAX`] tops at a mirror (F0 = 1).
pub const FLUID_REFLECTION_BASE_F0: f32 = 0.02;
/// Largest `surfaceReflectivity`; packing clamps to it. Packing-only.
pub const FLUID_REFLECTIVITY_MAX: f32 = 50.0;
/// Per-vertex probe index of a face no binding names: it reflects nothing.
pub const FLUID_REFLECTION_NO_PROBE: u32 = u32::MAX;
/// Lighting-mask bits the probe term needs all of, since the capture bakes
/// every term together: `LightTermMask::ALL`, read literally.
pub const FLUID_REFLECTION_ALL_TERMS: u32 = LightTermMask::ALL.bits();
/// Below this a reflected-ray component is treated as parallel to its slab,
/// and a lookup direction this short (squared, m²) has no direction.
pub const FLUID_REFLECTION_DIRECTION_EPSILON: f32 = 1.0e-6;
/// Floor on the union coverage before the composite divides by it.
pub const FLUID_REFLECTION_COVERAGE_EPSILON: f32 = 1.0e-4;
/// Floor on a stored reference channel before the live ratio divides by it;
/// a zero channel's term is dropped outright, so this only keeps the divide
/// off zero.
pub const FLUID_REFLECTION_REFERENCE_FLOOR: f32 = 1.0e-30;
/// Largest value of one unorm10 share field.
pub const FLUID_REFLECTION_UNORM10_MAX: u32 = 1023;
/// Least height a reflected unit ray keeps above the horizon before the
/// search, about 0.06°: a pixel-style cell's tilted normal can mirror a
/// grazing view below the water, where the probe reflects nothing.
pub const FLUID_REFLECTION_RAY_MIN_Y: f32 = 1.0e-3;

/// Whether the frame's lighting mask draws either reflection layer (the probe
/// term and the screen-space layer share this gate): every lighting bit on,
/// since the capture bakes every term together.
pub fn reflection_mask_on(mask: u32) -> bool {
    (mask & FLUID_REFLECTION_ALL_TERMS) == FLUID_REFLECTION_ALL_TERMS
}

/// Whether the view ray reaches the face from its up side. Reads the
/// interpolated outward normal, never the viewer-flipped shading normal.
pub fn reflection_seen_from_above(outward: Vec3, view: Vec3) -> bool {
    outward.dot(view) > 0.0
}

/// Whether a fragment draws either reflection layer (the probe term and the
/// screen-space layer share this gate); otherwise it renders exactly as
/// without reflection.
pub fn reflection_gate(
    probe: u32,
    outward: Vec3,
    view: Vec3,
    mask: u32,
    reflectivity: f32,
) -> bool {
    probe != FLUID_REFLECTION_NO_PROBE
        && reflectivity > 0.0
        && reflection_seen_from_above(outward, view)
        && reflection_mask_on(mask)
}

/// The view ray mirrored about the flat outward normal, for a unit `view`
/// (fragment to eye) and unit `outward`.
pub fn reflection_mirror(view: Vec3, outward: Vec3) -> Vec3 {
    outward * (2.0 * view.dot(outward)) - view
}

/// The reflected unit ray kept in the upper hemisphere. A ray at or above
/// [`FLUID_REFLECTION_RAY_MIN_Y`] returns unchanged, so every ray clear of
/// the horizon searches exactly as mirrored; a lower one has its height
/// raised to the floor and is renormalized, its azimuth kept. A pixel-style
/// cell's tilt can mirror a grazing view below the water, and a flat
/// mirror's grazing ray reaches the floor too (an eye 8 cm above the plane
/// looking 80 m or more away).
pub fn reflection_above_horizon(ray: Vec3) -> Vec3 {
    if ray.y >= FLUID_REFLECTION_RAY_MIN_Y {
        return ray;
    }
    Vec3::new(ray.x, FLUID_REFLECTION_RAY_MIN_Y, ray.z).normalize()
}

/// Where the reflected ray from `origin` leaves the projection box: the
/// runtime slab test, nearest exit over the three slabs. A component near
/// zero is nudged off it rather than divided by. The origin may lie past
/// the box (water outside an authored box; every fragment of a derived box,
/// whose floor is the capture plane 2 mm above the water). A slab whose exit
/// lies at or behind the origin (past a face the ray leaves through) does
/// not stop the ray, which ends at another slab's exit, so an outward ray
/// never collapses onto its origin; an inward ray, and one rising through a
/// floor it starts below, exits every slab ahead. An origin past such faces
/// of all three slabs keeps itself.
pub fn reflection_box_hit(origin: Vec3, ray: Vec3, box_min: Vec3, box_max: Vec3) -> Vec3 {
    let nudged = Vec3::select(
        ray.cmplt(Vec3::ZERO),
        Vec3::splat(-FLUID_REFLECTION_DIRECTION_EPSILON),
        Vec3::splat(FLUID_REFLECTION_DIRECTION_EPSILON),
    );
    let safe = Vec3::select(
        ray.abs()
            .cmplt(Vec3::splat(FLUID_REFLECTION_DIRECTION_EPSILON)),
        nudged,
        ray,
    );
    let t0 = (box_min - origin) / safe;
    let t1 = (box_max - origin) / safe;
    let far = t0.max(t1);
    let lead = far.x.max(far.y.max(far.z));
    let ahead = Vec3::select(far.cmpgt(Vec3::ZERO), far, Vec3::splat(lead));
    let t = ahead.x.min(ahead.y.min(ahead.z)).max(0.0);
    origin + ray * t
}

/// Water's tile lookup direction: from the capture point to the reflected
/// point (the distance search's hit, or the box hit), clamped to the horizon
/// when it lies below the capture point. A point on the capture point itself
/// has no direction and takes the reflected ray's. A glossy face of any
/// facing clamps about its own axis instead
/// ([`reflection_lookup_about`](super::reflection_hemisphere::reflection_lookup_about)),
/// which about +Y returns this bit for bit.
pub fn reflection_lookup(hit: Vec3, capture_point: Vec3, ray: Vec3) -> Vec3 {
    let toward = hit - capture_point;
    let level = Vec3::new(toward.x, toward.y.max(0.0), toward.z);
    if level.dot(level) < FLUID_REFLECTION_DIRECTION_EPSILON {
        Vec3::new(ray.x, ray.y.max(0.0), ray.z)
    } else {
        level
    }
}

/// Normalized tile UV for `direction`: the octahedral texel coordinate
/// (`octahedral::irradiance_tile_texel_coord`) over the tile dimension.
pub fn reflection_tile_uv(direction: Vec3, tile_dimension: u32, tile_border: u32) -> Vec2 {
    let dimension = tile_dimension as f32;
    let border = tile_border as f32;
    let interior = dimension - 2.0 * border;
    let oct = Vec2::from(encode_unquantized_uv(direction.x, direction.y, direction.z));
    (Vec2::splat(border) + oct * interior) / dimension
}

/// Schlick Fresnel with base reflectance 0.02 × `reflectivity`, topping at
/// 1. `cos_theta` is between the view-to-eye vector and the outward normal.
pub fn reflection_fresnel(cos_theta: f32, reflectivity: f32) -> f32 {
    let f0 = (FLUID_REFLECTION_BASE_F0 * reflectivity).min(1.0);
    let m = 1.0 - cos_theta.clamp(0.0, 1.0);
    let m2 = m * m;
    f0 + (1.0 - f0) * (m2 * m2 * m)
}

/// The screen sample of a miss, `(c·SSR, c)` at c = 0: what the reflection
/// pass clears its target to and a texel no reflecting draw wrote reads, so
/// the fragment draws the probe term alone. CPU-only: the shader writes it as
/// a literal.
pub const REFLECTION_SCREEN_MISS: Vec4 = Vec4::ZERO;

/// The screen-space layer over the probe term, both over the straight-alpha
/// `surface` (surface over fog, or the surface alone), as one straight-alpha
/// output. `fresnel` is F unshadowed (Fresnel × the eye's band), `shadow` the
/// probe's capture-shadow weight s, `screen` the reflection target's
/// premultiplied `(c·SSR, c)`. The reflected colour is
/// `F·[c·SSR + (1 − c)·s·Probe]` at weight `W = F·[c + (1 − c)·s]`, over the
/// surface at coverage `W + (1 − W)·a`; blended over a scene it equals the
/// reflected colour plus `(1 − W)·(surface over scene)`, so opacity never
/// dims either layer. At c = 0 it is the probe term alone at weight `F·s`.
///
/// IP rule (owner review to change, rendering_pipeline.md §7.3a): s scales
/// the probe's share alone and never gates, selects or weights the
/// screen-space term, so its contribution `F·c·SSR` is the same at every s.
pub fn reflection_layered_composite(
    surface: Vec4,
    probe: Vec3,
    shadow: f32,
    screen: Vec4,
    fresnel: f32,
) -> Vec4 {
    let confidence = screen.w;
    let probe_share = (1.0 - confidence) * shadow;
    let reflected = fresnel * (screen.truncate() + probe * probe_share);
    let weight = fresnel * (confidence + probe_share);
    let coverage = weight + (1.0 - weight) * surface.w;
    let rgb = (reflected + surface.truncate() * ((1.0 - weight) * surface.w))
        / coverage.max(FLUID_REFLECTION_COVERAGE_EPSILON);
    rgb.extend(coverage)
}

/// Everything one fluid fragment's probe term reads besides its surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FluidReflectionFragment {
    /// The face's flat per-vertex probe index.
    pub probe: u32,
    pub camera: Vec3,
    pub world_position: Vec3,
    /// The interpolated outward face normal, any length; normalized as the
    /// shader does.
    pub outward: Vec3,
    pub light_term_mask: u32,
    /// The row's packed reflectivity (`surface.z`).
    pub reflectivity: f32,
    /// The scene's reflection style (`FluidReflectionStyle::uniform_value`).
    pub style: u32,
    /// The unwarped texel UV: the normalized UV times the face texture's
    /// dimensions, before drift, wave or cell offsets.
    pub texel_uv: Vec2,
    /// The face's texel axes (`reflection_texel_axes` of the fragment's
    /// derivatives).
    pub axes: FluidTexelAxes,
    /// The animation clock and the fade footprint the warp reads, so the
    /// cell's offset is the one its albedo displays.
    pub time: f32,
    pub texels_per_pixel: f32,
    /// The face's probe's install fade, flat from the vertex stage
    /// (`reflection_probe_pool::resolve_probe_fade`): 1 for a settled or
    /// all-resident probe.
    pub probe_fade: f32,
}

/// The fragment's output as `fs_main_reflecting`'s tail computes it from
/// `surface` (the fog reference's output) and `screen`, the reflection
/// target's premultiplied `(c·SSR, c)` at this fragment
/// ([`REFLECTION_SCREEN_MISS`] for the probe term alone): unchanged when the
/// gate is off, else the probe's capture, sampled toward the distance
/// search's lookup and scaled by the live-lighting ratio toward that same
/// direction, with the screen-space layer over it
/// ([`reflection_layered_composite`]), composited over the surface. F is the
/// Fresnel weight times the eye's band times the probe's install fade,
/// unshadowed: the fade scales the whole stack, probe term, screen-space
/// layer and planar fill alike, and at 0 the fragment keeps its surface
/// exactly as an unbound face does. An eye within
/// [`super::fog::FLUID_FOG_BAND`] above the plane scales both layers by its
/// height through the band, the fog's own proximity ([`fog_proximity`]),
/// reaching 0 at the plane, so an eye bobbing there never flips the mirror.
/// The search's weight s (0 in the capture shadow, fading in over the pinned
/// capture texels of angle beside it) scales the probe's share alone.
/// The reflection starts from the style's point (the fragment, or its texel
/// cell's centre, held to the probe's box at a wall rim, about the cell's
/// tilted normal) and sees the eye from there, so every fragment of a
/// pixel-style cell reads one search, one sample and one weight; a mirrored
/// ray at the horizon is lifted above it ([`reflection_above_horizon`])
/// before the search. `sample(layer, uv)`
/// reads the colour tile and `distance(layer, uv)` the distance tile, both
/// at level 0. The layer comes from the face's probe index alone.
// Mirrors `fs_main_reflecting`'s tail, so its inputs stay the shader's own.
#[allow(clippy::too_many_arguments)]
pub fn reflection_fragment(
    surface: Vec4,
    screen: Vec4,
    fragment: &FluidReflectionFragment,
    probes: &[ReflectionProbeRecord],
    tile: [u32; 2],
    lights: &FluidReflectionLights<'_>,
    sample: impl Fn(u32, Vec2) -> Vec3,
    distance: impl Fn(u32, Vec2) -> f32,
) -> Vec4 {
    let view = (fragment.camera - fragment.world_position).normalize_or_zero();
    let outward = fragment.outward.normalize();
    if !reflection_gate(
        fragment.probe,
        outward,
        view,
        fragment.light_term_mask,
        fragment.reflectivity,
    ) || fragment.probe_fade <= 0.0
    {
        return surface;
    }
    let probe = &probes[fragment.probe as usize];
    let point = reflection_point(
        fragment.style,
        fragment.texel_uv,
        fragment.world_position,
        outward,
        fragment.axes,
        fragment.time,
        fragment.texels_per_pixel,
        Vec3::from(probe.box_min),
        Vec3::from(probe.box_max),
        Vec3::from(probe.capture_point),
    );
    let view = (fragment.camera - point.position).normalize_or_zero();
    let ray = reflection_above_horizon(reflection_mirror(view, point.normal));
    // IP rule (owner review to change, rendering_pipeline.md §7.3a): the probe
    // lookup is keyed to its own search from this fragment or cell point,
    // never to the screen-space hit, its depth or its screen position;
    // `screen` reaches the composite alone.
    let search = reflection_search(
        point.position,
        ray,
        Vec3::from(probe.box_min),
        Vec3::from(probe.box_max),
        Vec3::from(probe.capture_point),
        tile,
        |uv| distance(probe.water_tile, uv),
    );
    // The sums pass's output for this probe this frame, blended toward the
    // lookup: no fragment evaluates a stored light.
    let sums = reflection_probe_sums(&FluidProbeGpu::pack(probe, probe.water_tile).lights, lights);
    let capture = sample(
        probe.water_tile,
        reflection_tile_uv(search.lookup, tile[0], tile[1]),
    ) * reflection_ratio_from_up_sums(&sums, search.lookup);
    let band = fog_proximity(fragment.camera, fragment.world_position, outward);
    let fresnel =
        reflection_fresnel(view.dot(outward), fragment.reflectivity) * band * fragment.probe_fade;
    reflection_layered_composite(surface, capture, search.weight, screen, fresnel)
}

#[cfg(test)]
#[path = "reflection_tests.rs"]
mod tests;
