// Cutout fill — draws a far cutout's holes shut where the walls of its own
// relief close them, in place of marching to one of the several texels in the
// pixel. See: context/lib/rendering_pipeline.md §7.2, §7.3 (Surface Depth)
//
// Composed only with the shaders that draw cutouts: the cutout pre-passes, and
// the cutout copies of forward, the glossy overlay, the glossy floor's march
// (`render/cutout_fill.rs`) and the mover shader
// (`render/kinematic_brush/see_through.rs`). Opaque and glass shaders, the
// movers' own among them, never carry it.
//
// Like `surface_depth.wgsl`, which must be composed beside it, it declares no
// bindings and calls no derivative. It resolves `spec_texture` and `material`
// from its consumer.
//
// The pre-pass alone decides coverage, from `CutoutFill.amount`; the others
// reach the same number from the same inputs and only shade by it.
//
// The CPU authority is `postretro_render_cpu::surface_depth`'s `cutout.rs`,
// which also proves the closing reach. A function mirroring one there keeps its
// name; `cutout_shading_normal` has no mirror.

// A cutout's fields of `material.surface_depth_march`; all zero never fills.
const CUTOUT_COVERAGE_SHIFT: u32 = 13u;
const CUTOUT_COVERAGE_MASK: u32 = 0x7u;
const CUTOUT_REACH_U_SHIFT: u32 = 20u;
const CUTOUT_REACH_V_SHIFT: u32 = 26u;
const CUTOUT_REACH_MASK: u32 = 0x3Fu;

const CUTOUT_FILL_LOD_START: f32 = 1.0;
const CUTOUT_FILL_LOD_RANGE: f32 = 1.0;
const CUTOUT_FADE_LOD_START: f32 = 1.0;
const CUTOUT_FADE_LOD_RANGE: f32 = 2.0;

struct CutoutFill {
    // 0 marches and cuts as ever; 1 is the settled average. Any value above 0
    // is a hole proven shut, so the pre-pass keeps the pixel whole.
    amount: f32,
    // Mean depth below the peak at which the blocked rays strike a wall, as a
    // fraction of the relief scale.
    wall_drop: f32,
};

// Texels of sideways travel, over one relief scale of descent, that must strike
// a bar, along u and v. 0 on an axis no travel closes.
fn cutout_closing_reach() -> vec2<f32> {
    let packed = material.surface_depth_march;
    return vec2<f32>(
        f32((packed >> CUTOUT_REACH_U_SHIFT) & CUTOUT_REACH_MASK),
        f32((packed >> CUTOUT_REACH_V_SHIFT) & CUTOUT_REACH_MASK),
    ) * 0.5;
}

// The bars' share of the texture.
fn cutout_coverage() -> f32 {
    return f32((material.surface_depth_march >> CUTOUT_COVERAGE_SHIFT) & CUTOUT_COVERAGE_MASK)
        / 8.0;
}

// This fragment's fill. The surface frame is `surface_depth_resolve`'s, solved
// the same way behind the same guards, with the relief scale unfaded: whether a
// wall closes a hole must not depend on how far a fade has sunk it.
//
// Every test that can see a NaN is written `!(x > lo)`, so one leaves the hole
// to the march.
fn cutout_fill(
    ddx_uv: vec2<f32>,
    ddy_uv: vec2<f32>,
    ddx_world: vec3<f32>,
    ddy_world: vec3<f32>,
    geo_normal: vec3<f32>,
    view_to_eye: vec3<f32>,
    view_distance: f32,
) -> CutoutFill {
    let open = CutoutFill(0.0, 0.0);
    let reach = cutout_closing_reach();
    if !(reach.x > 0.0 || reach.y > 0.0) {
        return open;
    }
    // The finest level: the CPU packs no reach for any other base mip.
    let dims = vec2<f32>(textureDimensions(spec_texture, 0));
    let footprint = max(length(ddx_uv * dims), length(ddy_uv * dims));
    let lod = log2(max(footprint, SURFACE_DEPTH_EPS));
    if !(lod > CUTOUT_FILL_LOD_START) {
        return open;
    }

    let det = ddx_uv.x * ddy_uv.y - ddx_uv.y * ddy_uv.x;
    if !(abs(det) > SURFACE_DEPTH_DET_EPS) {
        return open;
    }
    let w_u = (ddx_world * ddy_uv.y - ddy_world * ddx_uv.y) / det;
    let w_v = (ddy_world * ddx_uv.x - ddx_world * ddy_uv.x) / det;
    let scale_u = length(w_u);
    let scale_v = length(w_v);
    if !(scale_u > SURFACE_DEPTH_EPS && scale_u < SURFACE_DEPTH_MAX_UV_SCALE_M)
        || !(scale_v > SURFACE_DEPTH_EPS && scale_v < SURFACE_DEPTH_MAX_UV_SCALE_M) {
        return open;
    }
    let t_raw = w_u - geo_normal * dot(w_u, geo_normal);
    let b_raw = w_v - geo_normal * dot(w_v, geo_normal);
    if !(dot(t_raw, t_raw) > SURFACE_DEPTH_EPS) || !(dot(b_raw, b_raw) > SURFACE_DEPTH_EPS) {
        return open;
    }
    let texels_per_m = vec2<f32>(1.0 / scale_u, 1.0 / scale_v) * dims;

    var scale_m = material.surface_depth_meters;
    if SURFACE_DEPTH_TEXEL_MODE == 1u {
        scale_m = scale_m / sqrt(max(texels_per_m.x * texels_per_m.y, SURFACE_DEPTH_EPS));
    }
    scale_m = min(scale_m, SURFACE_DEPTH_MAX_METERS);
    let band = material.surface_depth_peak_raise - material.surface_depth_trough;
    if !(scale_m > SURFACE_DEPTH_EPS) || !(band > 0.0) {
        return open;
    }

    let descent = dot(view_to_eye, geo_normal);
    if !(descent > SURFACE_DEPTH_MIN_DESCENT) {
        return open;
    }
    // An eye down among the bars starts below their tops, which the reach
    // assumes the ray crosses.
    if !(view_distance * descent >= material.surface_depth_peak_raise * scale_m) {
        return open;
    }

    // Texels moved sideways while sinking one relief scale.
    let travel = abs(vec2<f32>(
        dot(view_to_eye, normalize(t_raw)),
        dot(view_to_eye, normalize(b_raw)),
    )) * texels_per_m * (scale_m / descent);
    // The share of that descent by which the ray must have struck a bar.
    var struck = 2.0;
    if reach.x > 0.0 && travel.x >= reach.x {
        struck = reach.x / travel.x;
    }
    if reach.y > 0.0 && travel.y >= reach.y {
        struck = min(struck, reach.y / travel.y);
    }
    if !(struck <= 1.0) {
        return open;
    }
    return CutoutFill(
        min((lod - CUTOUT_FILL_LOD_START) / CUTOUT_FILL_LOD_RANGE, 1.0),
        0.5 * struck * band,
    );
}

// The relief fade of any cutout, in place of `surface_depth_lod_fade`, whether
// or not its walls can ever close a hole. Under a fill still blending in, the
// march is half of the blend and runs whole; a whole fill reads nothing from it,
// so it is skipped.
fn cutout_lod_fade(lod: f32, amount: f32) -> f32 {
    if amount >= 1.0 {
        return 0.0;
    }
    if amount > 0.0 {
        return 1.0;
    }
    return clamp(1.0 - (lod - CUTOUT_FADE_LOD_START) / CUTOUT_FADE_LOD_RANGE, 0.0, 1.0);
}

// Share of the direct light a filled fragment takes: the bars'. A wall strikes
// dark. Exactly 1 with no fill.
fn cutout_lit_share(fill: CutoutFill) -> f32 {
    return 1.0 + (cutout_coverage() - 1.0) * fill.amount;
}

// The struck face's normal turning to the bar tops'. Squared, so a wall keeps
// its own shade through the start of the blend. `marched` itself with no fill:
// renormalizing would move its last bits.
fn cutout_shading_normal(marched: vec3<f32>, top: vec3<f32>, fill: CutoutFill) -> vec3<f32> {
    if !(fill.amount > 0.0) {
        return marched;
    }
    return normalize(mix(marched, top, fill.amount * fill.amount));
}

// The ambient term's occlusion: the march's own, blending to the average over
// bar tops and struck walls.
fn cutout_indirect_ao(marched: f32, fill: CutoutFill, light_terms: u32) -> f32 {
    if !(fill.amount > 0.0) {
        return marched;
    }
    var walls = 1.0;
    if (light_terms & LIGHT_TERM_DEPTH_AO) != 0u {
        walls = 1.0 - SURFACE_DEPTH_AO_STRENGTH * clamp(fill.wall_drop, 0.0, 1.0);
    }
    let bars = cutout_coverage();
    return mix(marched, bars + (1.0 - bars) * walls, fill.amount);
}
