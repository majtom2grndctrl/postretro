// Volumetric fog / beam raymarch.
// See: context/lib/rendering_pipeline.md §7.5
//
// Compute pass over a low-resolution scatter target; one thread per low-res texel.
// Reconstructs a world-space ray from the camera and the full-resolution depth buffer.
// Marches through the fog volume AABB buffer accumulating:
//   - Octahedral-atlas ambient scatter: HG-weighted blend of a world-up and a
//     view-derived irradiance read. The blend weight is the
//     per-volume anisotropy; at runtime the view-derived read sits on the HG
//     lobe peak, so the weight collapses to saturate(g).
//   - Dynamic spot-light beam scatter (shadow map occlusion)
//   - Dynamic point-light scatter
// Writes accumulated in-scattering radiance to an RGBA16F storage texture.
//
// Bind groups:
//   group 0  Frame uniforms (shared with forward; reads the light-term snapshot)
//   group 1  Vacant (None in pipeline layout)
//   group 2  Vacant (None in pipeline layout)
//   group 3  SH volume (shared with forward)
//   group 4  Vacant (None in pipeline layout)
//   group 5  Spot shadow maps (shared with forward)
//   group 6  Fog resources: depth, AABB buffer, scatter output, fog params, spot lights, point lights, fog planes

// --- Group 0: Frame uniforms (prefix of forward.wgsl::Uniforms) ---

// This prefix ends immediately after `light_term_mask` at bytes 88..92. The
// group-0 buffer is uploaded before dev-tools UI can mutate its live state, so
// fog observes the same per-frame light-term snapshot as the forward pass.
struct Uniforms {
    view_proj: mat4x4<f32>,
    camera_position: vec3<f32>,
    ambient_floor: f32,
    light_count: u32,
    time: f32,
    light_term_mask: u32,
}

@group(0) @binding(0) var<uniform> uniforms: Uniforms;

const LIGHT_TERM_DYNAMIC_DIRECT: u32 = 0x20u;

// --- Group 3: SH volume (subset of forward bindings) ---

struct ShGridInfo {
    grid_origin: vec3<f32>,
    has_sh_volume: u32,
    cell_size: vec3<f32>,
    depth_tile_row_shift: u32,
    grid_dimensions: vec3<u32>,
    depth_tile_inv_width: f32,
    atlas_dimensions: vec2<u32>,
    tile_dimension: u32,
    tile_border: u32,
    atlas_tiles_per_row: u32,
    atlas_tile_rows: u32, // computed Rust-side but not read by this shader — tile placement derives from atlas_tiles_per_row
    tile_interior: u32,
    physical_tile_stride: u32,
    probe_occlusion: u32,
    tiles_per_layer: u32,
    atlas_layer_count: u32,
    depth_tile_inv_height: f32,
}

@group(3) @binding(1) var sh_total_atlas: texture_2d_array<f32>;
@group(3) @binding(2) var sh_atlas_sampler: sampler;
@group(3) @binding(10) var<uniform> sh_grid: ShGridInfo;

// Animated buffers (bindings 11, 12) and the depth-moment texture (binding 14)
// are declared to satisfy the shared group-3 layout but are not read here — the
// fog pass does not evaluate animation curves itself and samples the composed
// total atlas, so animated-light contributions are already reflected in the
// ambient scatter automatically. Fog also deliberately skips Chebyshev depth
// visibility, so it never reads the depth-moment texture.
struct AnimationDescriptor {
    period: f32,
    phase: f32,
    brightness_offset: u32,
    brightness_count: u32,
    base_color: vec3<f32>,
    color_offset: u32,
    color_count: u32,
    is_active: u32,
    direction_offset: u32,
    direction_count: u32,
}
@group(3) @binding(11) var<storage, read> anim_descriptors: array<AnimationDescriptor>;
@group(3) @binding(12) var<storage, read> anim_samples: array<f32>;
@group(3) @binding(14) var sh_depth_moments: texture_3d<u32>;
// Declared for the shared SH layout; fog weighs no depth visibility, so never reads it.
@group(3) @binding(18) var sh_depth_tiles: texture_2d<f32>;

// --- Group 5: Spot shadow maps ---

@group(5) @binding(0) var spot_shadow_depth: texture_depth_2d_array;
@group(5) @binding(1) var spot_shadow_compare: sampler_comparison;

// The array length MUST match `SHADOW_POOL_SIZE` in `lighting/spot_shadow.rs`
// (pinned by `light_space_matrices_array_len_matches_pool`); 96 × mat4x4<f32>
// is 6144 bytes, well under the 16 KiB uniform cap.
struct LightSpaceMatrices {
    m: array<mat4x4<f32>, 96>,
}
@group(5) @binding(2) var<uniform> light_space_matrices: LightSpaceMatrices;

// Dynamic POINT-light cube-array shadow depth. The fog pass shares group 5's
// BGL with the forward pass, so this binding is declared to keep the layout
// self-documenting; it is BOUND but NOT sampled in v1 (a future point-light
// beam-scattering extension would read it). Declared but unreferenced bindings
// are valid — wgpu only rejects a shader that references a binding absent from
// the BGL, not a BGL entry the shader omits.
//
// The `// CUBE_SHADOW_BINDING` tag marks this line for the no-cube variant: on an
// adapter without `CUBE_ARRAY_TEXTURES` the renderer strips it so the shared
// group-5 BGL can omit binding 5. Fog never references the binding, so stripping
// the declaration alone suffices (no body to neutralize). See
// `render::strip_point_shadow_cube`.
@group(5) @binding(5) var point_shadow_cube: texture_depth_cube_array; // CUBE_SHADOW_BINDING

// Maximum number of fog volumes the shader can process per frame.
// Must match MAX_FOG_VOLUMES in the Rust fog_volume module.
const MAX_FOG_VOLUMES: u32 = 16u;

// Upper bound on one SH anchor stride, in march steps: the clamp ceiling is
// `MAX_SH_RESAMPLE_STRIDE * step`, so a very small `fog_step_size` cannot push
// a stride beyond ~16m (default: 32 × 0.5m).
const MAX_SH_RESAMPLE_STRIDE: u32 = 32u;

// Upper bound on the depth-tap block size. Matches the FGD `fog_pixel_scale`
// range [1, 8]; runtime `pixel_scale` values truncate via the inner `break`s.
const MAX_PIXEL_SCALE: u32 = 8u;

// SH anchor lattice. The march reads the ambient probe pair at anchors along
// the ray and interpolates linearly between the two that bracket each step.
// The read is a dominant cost of the pass, so anchors sit as far apart as the
// image tolerates. Their stride is `SH_COVERAGE_CELLS` probe cells, scaled by
// distance band:
//
//   near, from the lattice origin   × 1
//   mid, from SH_STRIDE_MID_START   × SH_STRIDE_MID_SCALE
//   far, from SH_STRIDE_FAR_START   × SH_STRIDE_FAR_SCALE
//
// One cell near the camera: the view-derived directional read varies at the
// grid's spatial frequency (one cell), so a wider stride under-samples it.
// Linear interpolation across the skipped cells leaves slope kinks at the
// anchors, and anchors sit at constant `t` along each ray, so the kinks
// project to screen as concentric banding when the camera is inside the
// volume. One cell (Nyquist for a trilinear field) keeps the cache no coarser
// than the grid's own trilinear seams.
//
// Wider far away: fog nearer the camera attenuates those samples, so their
// kinks carry less of the pixel. When moving a threshold toward the camera,
// check for arcs about the view axis with the camera inside a volume.
//
// The lattice is fixed along the ray: an anchor's `t` never depends on where
// the ray enters fog, so anchors do not jump as the camera moves relative to
// a volume.
//
// The thresholds are fixed distances in metres along the ray, set here and
// nowhere else. A band starts at the first anchor of the previous band at or
// past its threshold, so segments abut at band changes for any probe spacing
// or step size. Required: MID_START <= FAR_START and 1 <= MID_SCALE <=
// FAR_SCALE, so strides never narrow along a ray.
//
// A uniform wide stride is rejected: it bands near the camera. The lattice
// origin differs between neighbouring pixels only by the march's own start
// jitter, so neighbours cross anchors on the same step when they enter fog
// together; measure the pass before adopting a wider per-pixel phase.
//
// Accepted limit: with the camera outside a volume, a ray's first read can sit
// up to one stride before the fog entry. It is still on the visible ray, never
// behind the depth surface, so a lighting edge just outside a fog front blends
// into up to one stride of fog. The validity-weighted probe sample keeps this
// safe wherever the visible air lies inside the baked probe hull.
//
// Tightening `--probe-spacing` shrinks the cell and every stride with it. Each
// band's stride is floored at one march step and capped at
// `MAX_SH_RESAMPLE_STRIDE` steps.
const SH_COVERAGE_CELLS: f32 = 1.0;
const SH_STRIDE_MID_START: f32 = 8.0;
const SH_STRIDE_FAR_START: f32 = 24.0;
const SH_STRIDE_MID_SCALE: f32 = 2.0;
const SH_STRIDE_FAR_SCALE: f32 = 4.0;

// --- Group 6: Fog resources ---

// 112 bytes; layout must match `FogVolume` in fx/fog_volume.rs. Each `vec3<f32>`
// is paired with a trailing scalar so WGSL's 16-byte vec3 alignment slots fill
// without internal padding holes. `plane_offset / plane_count` indexes into
// the `fog_planes` storage buffer (group 6 binding 6); `min_brightness`,
// `light_range`, `anisotropy`, and `ambient_scatter` fill the final 16-byte
// block.
//
// `center` and `half_diag` are shader-active precomputed fields. `inv_half_ext`
// stores the reciprocal per-axis half-extent and is live on the ellipsoid path
// (`shape_mode == 1.0`); the legacy radial path (`shape_mode == 0.0`) ignores
// it. `shape_mode` is a discriminant flag (0.0 = legacy radial sphere/capsule
// fade against `half_diag`, 1.0 = ellipsoid using `inv_half_ext`); compared
// with `> 0.5` to avoid float precision issues.
//
// `tint` multiplies the per-step scatter color after saturation. Default [1,1,1].
// `saturation` controls color vividness via luma-mix: 0=greyscale, 1=natural,
// >1=boosted. Default 1.0.
// `min_brightness` sets a scatter floor applied *before* tint, so the glow
// takes on the fog's color. Default 0.0.
// `tint`, `saturation`, `min_brightness`, `anisotropy`, and `ambient_scatter`
// are all baked at compile time — not runtime-settable.
struct FogVolume {
    min: vec3<f32>,
    density: f32,
    max_v: vec3<f32>,
    // World-unit fade band for primitive (plane-bounded) volumes. Semantic /
    // zero-plane volumes (`fog_lamp`, `fog_tube`) ignore this field and fall
    // back to `radial_falloff` for soft falloff.
    edge_softness: f32,
    center: vec3<f32>,
    half_diag: f32,
    inv_half_ext: vec3<f32>,      // live when shape_mode == 1.0 (ellipsoid)
    shape_mode: f32,              // 0.0 = radial, 1.0 = ellipsoid (compare `> 0.5`)
    tint: vec3<f32>,              // scatter color multiplier; [1,1,1] = no effect
    saturation: f32,              // luma-mix weight; 1.0 = natural; >1 = boosted
    radial_falloff: f32,
    glow: f32,
    plane_offset: u32,
    plane_count: u32,
    // pre-tint scatter floor; `max(step_scatter, min_brightness)` applied before saturation
    // and tint. Default 0.0 (no floor).
    min_brightness: f32,
    // per-volume light range multiplier; higher = lights reach farther inside fog.
    // Default 1.0 (same reach as open air).
    light_range: f32,
    // compiler-translated Henyey-Greenstein `g` from the authored scatter_bias KVP.
    anisotropy: f32,
    // SH ambient scatter scale. Default 1.0 (full ambient contribution).
    ambient_scatter: f32,
}

struct FogPointLight {
    position: vec3<f32>,
    range: f32,
    color: vec3<f32>,
    _pad: f32,
}

// Must match `FogParams` layout in fog_volume.rs::pack_fog_params.
// WGSL rounds the 100-byte struct to 112 via 16-byte alignment (from `mat4x4`);
// CPU side adds explicit `_pad2` to match.
struct FogParams {
    inv_view_proj: mat4x4<f32>,
    camera_position: vec3<f32>,
    step_size: f32,
    active_count: u32,
    near_clip: f32,
    far_clip: f32,
    point_count: u32,
    spot_count: u32,
}

// One entry per dynamic spot shadow slot. Packed CPU-side from MapLight +
// slot assignment so the fog shader doesn't have to reach into the forward
// pass's dynamic-light buffer.
//
// Layout must match fog_volume.rs::pack_fog_spot_lights:
//   0..12    position   (vec3<f32>)
//   12..16   slot       (u32; 0xFFFFFFFF = unused)
//   16..28   direction  (vec3<f32>, unit)
//   28..32   cos_outer  (f32)
//   32..44   color      (vec3<f32>, color × intensity)
//   44..48   range      (f32)
struct FogSpotLight {
    position: vec3<f32>,
    slot: u32,
    direction: vec3<f32>,
    cos_outer: f32,
    color: vec3<f32>,
    range: f32,
}

@group(6) @binding(0) var depth_texture: texture_depth_2d;
@group(6) @binding(1) var<storage, read> fog_volumes: array<FogVolume>;
@group(6) @binding(2) var scatter_output: texture_storage_2d<rgba16float, write>;
@group(6) @binding(3) var<uniform> fog: FogParams;
@group(6) @binding(4) var<storage, read> fog_spots: array<FogSpotLight>;
@group(6) @binding(5) var<storage, read> fog_points: array<FogPointLight>;
// Flat plane buffer indexed by per-volume `(plane_offset, plane_count)`. Each
// plane is `(nx, ny, nz, d)`; a sample is inside the volume iff
// `dot(pos, n) <= d` for every plane in the volume's range.
@group(6) @binding(6) var<storage, read> fog_planes: array<vec4<f32>>;

// --- SH ambient sampling ---
//
// Octahedral-atlas 8-probe blend helpers live in `sh_sample.wgsl`,
// concatenated after this source at pipeline-build time (fog_pass.rs
// `FOG_SHADER_SOURCE`). Fog uses the no-depth entry point: no surface normal
// (the evaluation direction is supplied by the fog pass), so validity exclusion
// of in-wall probes applies but backface and depth visibility do not.

const PI: f32 = 3.141592653589793;
const HG_MAX_G: f32 = 0.9;

// Interleaved Gradient Noise (Jimenez, "Next Generation Post Processing in
// Call of Duty: Advanced Warfare"). A cheap, well-distributed screen-space hash
// in [0, 1) keyed on integer pixel coordinates — mirrors the identical helper
// in fog_composite.wgsl. Used here to jitter each ray's march start so that
// neighboring pixels sample staggered `t` (see `ray_jitter`). Stable per output
// pixel (no temporal/per-frame term), so the resulting fine grain reads as
// stationary — it does not shimmer — matching the static pixelated fog
// aesthetic.
fn interleaved_gradient_noise(pixel: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
}

// Henyey-Greenstein phase: the standard cheap, single-parameter scattering lobe
// for fog/aerosol media — `g` alone shapes forward bias, so it maps directly
// onto the authored `scatter_bias` with no extra coefficients to bake.
// Not called in the hot path — `fog_directional_sh_weight` is built from this
// shape, and both serve as the mathematical derivation exercised by the CPU
// reference test in fog_pass.rs (see `directional_sh_weight_reference`).
// At runtime cos_theta is always 1.0, so `saturate(g)` is used directly.
fn hg_phase(cos_theta: f32, g: f32) -> f32 {
    let clamped_g = clamp(g, 0.0, HG_MAX_G);
    let g2 = clamped_g * clamped_g;
    let denom = 1.0 + g2 - 2.0 * clamped_g * clamp(cos_theta, -1.0, 1.0);
    return (1.0 - g2) / (4.0 * PI * pow(max(denom, 1.0e-4), 1.5));
}

// Returns a 0->1 blend weight steering how far the SH ambient shifts from the
// isotropic (world-up) read toward the view-derived read. The phase ratio gives
// the lobe's normalized prominence at this angle; multiplying by `g` caps the
// shift so a weakly-anisotropic volume can never swing fully to the directional
// read even where the lobe peaks. Not called in the shader — at runtime
// cos_theta is always 1.0 (the directional read evaluates toward -ray.direction),
// so the result reduces to `saturate(g)`, which is used directly. Retained as
// the derivation; see `directional_sh_weight_reference` in fog_pass.rs.
fn fog_directional_sh_weight(cos_theta: f32, g: f32) -> f32 {
    let clamped_g = clamp(g, 0.0, HG_MAX_G);
    if clamped_g <= 0.0 {
        return 0.0;
    }

    let uniform_phase = hg_phase(cos_theta, 0.0);
    let phase = hg_phase(cos_theta, clamped_g);
    let peak = hg_phase(1.0, clamped_g);
    let phase_weight = saturate((phase - uniform_phase) / max(peak - uniform_phase, 1.0e-6));
    return saturate(clamped_g * phase_weight);
}

// No surface-normal offset — the wall-bleed mitigation in forward.wgsl has no
// meaning in fog. The dual helper does no backface rejection (fog has no
// surface normal).
//
// One world position yields two atlas reads per probe (isotropic world-up +
// view-derived directional). Octahedral lookup is direction-dependent, so the
// shared helper performs both bilinear taps inside one 8-probe loop.
// `gi`/`gfrac` clamp the low side to the grid origin; the helper owns high-side
// edge clamping per probe.
fn sample_sh_fog_dual(
    world_pos: vec3<f32>,
    dir_a: vec3<f32>,
    dir_b: vec3<f32>,
) -> ShDirPair {
    if sh_grid.has_sh_volume == 0u {
        var zero: ShDirPair;
        zero.a = vec3<f32>(0.0);
        zero.b = vec3<f32>(0.0);
        return zero;
    }
    let cell_coord = (world_pos - sh_grid.grid_origin) /
        max(sh_grid.cell_size, vec3<f32>(1.0e-6));
    // Clamp before deriving the fraction so a sample below the grid origin
    // resolves to clamp-to-edge instead of biasing the blend toward the interior.
    let clamped = max(cell_coord, vec3<f32>(0.0));
    let gi = vec3<u32>(floor(clamped));
    let gfrac = fract(clamped);
    return sample_sh_indirect_corners_two_without_depth(
        gi,
        gfrac,
        normalize(dir_a),
        normalize(dir_b),
    );
}

// --- SH anchor lattice (see SH_COVERAGE_CELLS) ---
//
// These helpers are pure scalar expressions with no `var`, branch or loop: the
// renderer's tests evaluate them from this source on the CPU.

// One ray's anchor lattice. Segment `i` spans anchors `i` and `i + 1`. Segment
// indices and counts are whole numbers held as f32.
struct ShLattice {
    origin: f32,       // anchor 0
    near_stride: f32,
    near_count: f32,   // segments in the near band
    mid_start: f32,    // anchor `near_count`
    mid_stride: f32,
    mid_count: f32,    // segments in the mid band
    far_start: f32,    // anchor `near_count + mid_count`
    far_stride: f32,
}

// Anchor stride of the band whose multiplier is `scale`. `cell_min` is the
// smallest probe-cell axis; `step` is the march step.
fn sh_band_stride(scale: f32, cell_min: f32, step: f32) -> f32 {
    return clamp(
        SH_COVERAGE_CELLS * scale * cell_min,
        step,
        f32(MAX_SH_RESAMPLE_STRIDE) * step,
    );
}

// The lattice for a ray whose first anchor sits at `origin`. Each band runs
// whole strides from its start to the first anchor at or past the next
// threshold.
fn sh_lattice(origin: f32, cell_min: f32, step: f32) -> ShLattice {
    let near_stride = sh_band_stride(1.0, cell_min, step);
    let mid_stride = sh_band_stride(SH_STRIDE_MID_SCALE, cell_min, step);
    let far_stride = sh_band_stride(SH_STRIDE_FAR_SCALE, cell_min, step);
    let near_count = ceil(max(SH_STRIDE_MID_START - origin, 0.0) / near_stride);
    let mid_start = origin + near_count * near_stride;
    let mid_count = ceil(max(SH_STRIDE_FAR_START - mid_start, 0.0) / mid_stride);
    let far_start = mid_start + mid_count * mid_stride;
    return ShLattice(
        origin,
        near_stride,
        near_count,
        mid_start,
        mid_stride,
        mid_count,
        far_start,
        far_stride,
    );
}

// Index of the segment that brackets `t`. An anchor opens its own segment. The
// `min` keeps a `t` that rounds onto a band's end inside that band.
fn sh_lattice_segment(lattice: ShLattice, t: f32) -> f32 {
    let near = min(
        floor((t - lattice.origin) / lattice.near_stride),
        lattice.near_count - 1.0,
    );
    let mid = lattice.near_count + min(
        floor((t - lattice.mid_start) / lattice.mid_stride),
        lattice.mid_count - 1.0,
    );
    let far = lattice.near_count + lattice.mid_count
        + floor((t - lattice.far_start) / lattice.far_stride);
    let banded = select(
        select(far, mid, t < lattice.far_start),
        near,
        t < lattice.mid_start,
    );
    return max(banded, 0.0);
}

// Ray distance of anchor `index`. Every read position comes from here, so the
// end of one segment and the start of the next are the same value.
fn sh_lattice_point(lattice: ShLattice, index: f32) -> f32 {
    let mid_index = index - lattice.near_count;
    let far_index = mid_index - lattice.mid_count;
    let near = lattice.origin + index * lattice.near_stride;
    let mid = lattice.mid_start + mid_index * lattice.mid_stride;
    let far = lattice.far_start + far_index * lattice.far_stride;
    return select(select(far, mid, far_index < 0.0), near, mid_index < 0.0);
}

// Interpolation weight of the `hi` read for a step at `t`, between reads taken
// at `lo_t` and `hi_t`. Measured against the distance between the two reads,
// which is shorter than the stride where `hi_t` is clamped to the surface.
fn sh_segment_fraction(t: f32, lo_t: f32, hi_t: f32) -> f32 {
    return saturate((t - lo_t) / max(hi_t - lo_t, 1.0e-6));
}

// --- Shadow sampling (matches forward.wgsl::sample_spot_shadow) ---

fn sample_spot_shadow_pt(
    slot_index: u32,
    world_pos: vec3<f32>,
    light_proj: mat4x4<f32>,
) -> f32 {
    let light_clip = light_proj * vec4<f32>(world_pos, 1.0);
    if light_clip.w <= 0.0 {
        return 1.0;
    }
    let light_ndc = light_clip.xyz / light_clip.w;
    let uv = vec2<f32>(light_ndc.x * 0.5 + 0.5, light_ndc.y * -0.5 + 0.5);
    if uv.x < 0.0 || uv.x > 1.0
        || uv.y < 0.0 || uv.y > 1.0
        || light_ndc.z < 0.0 || light_ndc.z > 1.0 {
        return 1.0;
    }
    // textureSampleCompare is fragment-only; use textureLoad + manual compare.
    // Single-tap hard shadow is acceptable here — the volumetric integration
    // already smooths the result.
    let dims = textureDimensions(spot_shadow_depth);
    let tc = vec2<i32>(
        clamp(i32(uv.x * f32(dims.x)), 0, i32(dims.x) - 1),
        clamp(i32(uv.y * f32(dims.y)), 0, i32(dims.y) - 1),
    );
    let stored_depth = textureLoad(spot_shadow_depth, tc, i32(slot_index), 0);
    return select(0.0, 1.0, light_ndc.z <= stored_depth);
}

// --- World ray reconstruction from low-res fragment UV + full-res depth ---

struct ViewRay {
    origin: vec3<f32>,
    direction: vec3<f32>,
    /// World-space distance from camera to the first opaque surface. If the
    /// depth buffer sampled `1.0` (no geometry), this is the far clip.
    max_t: f32,
}

fn reconstruct_ray(uv: vec2<f32>, depth_ndc: f32) -> ViewRay {
    // Clip-space ray endpoints at the near plane (ndc.z=0) and at the sampled
    // depth. WGPU NDC xy is [-1, 1], depth is [0, 1].
    let ndc_xy = vec2<f32>(uv.x * 2.0 - 1.0, (1.0 - uv.y) * 2.0 - 1.0);
    let clip_near = vec4<f32>(ndc_xy, 0.0, 1.0);
    let clip_far = vec4<f32>(ndc_xy, 1.0, 1.0);
    let world_near = fog.inv_view_proj * clip_near;
    let world_far = fog.inv_view_proj * clip_far;
    let wn = world_near.xyz / world_near.w;
    let wf = world_far.xyz / world_far.w;
    let dir = normalize(wf - wn);

    var ray: ViewRay;
    ray.origin = fog.camera_position;
    ray.direction = dir;

    // Convert the sampled depth into a world-space ray distance. When
    // `depth_ndc == 1.0` the projected point is at infinity; cap at far clip.
    if depth_ndc >= 0.999999 {
        ray.max_t = fog.far_clip;
    } else {
        let clip_hit = vec4<f32>(ndc_xy, depth_ndc, 1.0);
        let world_hit = fog.inv_view_proj * clip_hit;
        let wp = world_hit.xyz / world_hit.w;
        ray.max_t = length(wp - ray.origin);
    }
    return ray;
}

// --- Compute entry ---

@compute @workgroup_size(8, 8, 1)
fn cs_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let out_dims = textureDimensions(scatter_output);
    if gid.x >= out_dims.x || gid.y >= out_dims.y {
        return;
    }
    let depth_dims = textureDimensions(depth_texture);
    let uv = (vec2<f32>(gid.xy) + vec2<f32>(0.5)) / vec2<f32>(out_dims);

    // Min-over-block depth tap: take the closest hit across every full-res
    // depth texel covered by this low-res scatter texel. A single nearest
    // sample lets fog bleed through thin silhouettes when the sub-pixel that
    // actually contained the foreground geometry isn't the one we picked;
    // min-reducing the block selects the nearest surface, which is the right
    // upper bound for the ray's `max_t`. The loop is bounded by the compile-
    // time constant `MAX_PIXEL_SCALE` so WGSL can unroll/bound it; runtime
    // `pixel_scale` values truncate via the inner `break`s. The
    // `min(..., depth_dims - 1)` clamp handles window sizes that aren't an
    // exact multiple of `pixel_scale`.
    let ps_x = depth_dims.x / out_dims.x;
    let ps_y = depth_dims.y / out_dims.y;
    let base = vec2<u32>(gid.x * ps_x, gid.y * ps_y);
    // depth_dims is always > 0 (the surface depth texture is never zero-sized), so this subtraction never wraps.
    let depth_max = depth_dims - vec2<u32>(1u);
    var depth_ndc: f32 = 1.0;
    for (var dy: u32 = 0u; dy < MAX_PIXEL_SCALE; dy = dy + 1u) {
        if dy >= ps_y { break; }
        for (var dx: u32 = 0u; dx < MAX_PIXEL_SCALE; dx = dx + 1u) {
            if dx >= ps_x { break; }
            let sx = min(base.x + dx, depth_max.x);
            let sy = min(base.y + dy, depth_max.y);
            let sample = textureLoad(depth_texture, vec2<i32>(vec2<u32>(sx, sy)), 0);
            depth_ndc = min(depth_ndc, sample);
        }
    }
    let ray = reconstruct_ray(uv, depth_ndc);

    let step = max(fog.step_size, 1.0e-3);
    let start_t = fog.near_clip;
    var transmittance: f32 = 1.0;
    var accum: vec3<f32> = vec3<f32>(0.0);

    // Per-pixel ray-start jitter (decorrelates constant-`t` integration shells).
    //
    // The march uses a constant world-space `step` and — when the camera is
    // inside a volume — every ray starts at `start_t = near_clip` (the slab
    // entry `t_near` is negative inside the box, so `enter` clamps to the same
    // `near_clip` for all rays). Constant start + constant step means every ray
    // samples the SAME set of `t` values, so the fixed-step Riemann quadrature
    // error of the base scatter/extinction integral is identical across
    // neighboring pixels. That shared error forms iso-`t` shells; projected to
    // screen, iso-`t` shells centered on the camera read as concentric rings
    // about the view axis. This is independent of `scatter_bias` — it is in the
    // base ambient-scatter + `exp(-density·step)` accumulation, present even
    // when the directional SH term collapses (g→0).
    //
    // Standard cure (Frostbite et al.): offset each ray's first sample by a
    // per-pixel pseudo-random fraction of one step. Neighboring pixels then
    // sample staggered `t`, so the constant-`t` shells dissolve into fine noise.
    // Offsetting the phase of a fixed-width forward-accumulated rectangle rule
    // does not bias the integral (the step width and `exp(-density·step)`
    // transmittance per step are unchanged); it only stratifies WHERE each
    // ray's samples land. The SH anchor lattice takes the same offset as its
    // origin, so with the camera inside a volume the first anchor is the first
    // march step.
    //
    // Keyed on the output pixel (`gid.xy`) with no temporal term, so the grain
    // is stationary frame-to-frame — no shimmer, matching the static fog look.
    // Range [0, 1).
    let ray_jitter = interleaved_gradient_noise(vec2<f32>(gid.xy));

    // Cap the iteration count so a huge far distance doesn't hang the shader.
    // A ray marches at most `max_steps × step` of fog (128m at the default
    // 0.5m), so a smaller `fog_step_size` shortens that reach.
    let max_steps: u32 = 256u;
    // Loop over the CPU-tracked prefix (`fog.spot_count`) instead of
    // `arrayLength(&fog_spots)` so a frame that uploads fewer spots than the
    // previous frame doesn't re-iterate stale records left in the buffer
    // (the buffer is sized for SHADOW_POOL_SIZE and never shrinks).
    // Dynamic direct is one term across all receivers, so its frame-uniform
    // gate disables both spot-beam and point-light scatter together.
    let use_dynamic_direct =
        (uniforms.light_term_mask & LIGHT_TERM_DYNAMIC_DIRECT) != 0u;
    let spot_count = select(0u, fog.spot_count, use_dynamic_direct);
    let point_count = select(0u, fog.point_count, use_dynamic_direct);

    // --- Slab-clip prologue ---------------------------------------------------
    // Compute the union of [t_enter, t_exit] intervals over all active fog
    // volumes, clamped to [start_t, ray.max_t]. The march only iterates inside
    // these sub-intervals; an empty union skips the loop entirely.
    //
    // IEEE-inf on zero ray-direction components is the standard slab-test
    // behavior — `(min - origin) / 0` propagates to ±inf and the min/max
    // composition handles axis-aligned rays correctly without epsilon hacks.
    let inv_d = vec3<f32>(1.0) / ray.direction;

    // We track raw [enter, exit] hits per active volume, then sort-merge into
    // a disjoint union. Array sized to MAX_FOG_VOLUMES. `raw_idx` carries the
    // original `fog_volumes` index for each hit so the inlined per-step volume
    // sampling can iterate only volumes whose AABB the ray crosses (a strict
    // subset of `fog.active_count`).
    var raw_enter: array<f32, MAX_FOG_VOLUMES>;
    var raw_exit: array<f32, MAX_FOG_VOLUMES>;
    var raw_idx: array<u32, MAX_FOG_VOLUMES>;
    var raw_count: u32 = 0u;

    let vc = fog.active_count;
    for (var i: u32 = 0u; i < vc; i = i + 1u) {
        let v = fog_volumes[i];
        let t_min = (v.min - ray.origin) * inv_d;
        let t_max = (v.max_v - ray.origin) * inv_d;
        let t_lo = min(t_min, t_max);
        let t_hi = max(t_min, t_max);
        let t_near = max(max(t_lo.x, t_lo.y), t_lo.z);
        let t_far = min(min(t_hi.x, t_hi.y), t_hi.z);

        if t_near < t_far && t_far > start_t && t_near < ray.max_t {
            let enter = max(t_near, start_t);
            let exit = min(t_far, ray.max_t);
            if enter < exit {
                if raw_count < MAX_FOG_VOLUMES {
                    raw_enter[raw_count] = enter;
                    raw_exit[raw_count] = exit;
                    raw_idx[raw_count] = i;
                    raw_count = raw_count + 1u;
                }
            }
        }
    }

    // Merge raw hits into a disjoint, sorted union.
    // `fog.active_count` is capped at MAX_FOG_VOLUMES, so raw_count <=
    // MAX_FOG_VOLUMES is always satisfied — no overflow path is needed.
    var union_enter: array<f32, MAX_FOG_VOLUMES>;
    var union_exit: array<f32, MAX_FOG_VOLUMES>;
    var union_count: u32 = 0u;

    // Selection sort by enter (raw_count <= MAX_FOG_VOLUMES, so O(n^2) is fine).
    for (var a: u32 = 0u; a < raw_count; a = a + 1u) {
        var best = a;
        for (var b: u32 = a + 1u; b < raw_count; b = b + 1u) {
            if raw_enter[b] < raw_enter[best] {
                best = b;
            }
        }
        if best != a {
            let te = raw_enter[a];
            let tx = raw_exit[a];
            let ti = raw_idx[a];
            raw_enter[a] = raw_enter[best];
            raw_exit[a] = raw_exit[best];
            raw_idx[a] = raw_idx[best];
            raw_enter[best] = te;
            raw_exit[best] = tx;
            raw_idx[best] = ti;
        }
    }
    // Sweep-merge overlapping/touching intervals.
    for (var k: u32 = 0u; k < raw_count; k = k + 1u) {
        let e = raw_enter[k];
        let x = raw_exit[k];
        if union_count == 0u || e > union_exit[union_count - 1u] {
            union_enter[union_count] = e;
            union_exit[union_count] = x;
            union_count = union_count + 1u;
        } else {
            union_exit[union_count - 1u] = max(union_exit[union_count - 1u], x);
        }
    }

    // No fog volume intersects the ray — skip the march entirely.
    if union_count == 0u {
        textureStore(scatter_output, vec2<i32>(gid.xy), vec4<f32>(accum, 1.0 - transmittance));
        return;
    }

    var step_count: u32 = 0u;

    // The octahedral irradiance read is an 8-probe loop, with two bilinear atlas
    // taps per probe for fog's iso/dir pair. The grid is coarser than the march
    // step, so the pair is read at the ray's anchor lattice (see
    // SH_COVERAGE_CELLS) and each step interpolates linearly between the two
    // anchors that bracket it.
    //
    // The lattice depends only on the pixel, the probe spacing, the step size
    // and the near clip, and the segment a step uses is a function of the
    // lattice and that step's `t`. So which two reads a step blends does not
    // depend on where the ray enters fog, which earlier steps had density, or
    // where the `transmittance < 0.01` early-out fires. Animated
    // density moves that early-out by a step from frame to frame; a schedule
    // counted in steps or carried from step to step would let it change which
    // reads a step blends, and flicker.
    //
    // Strides scale with the SH grid cell size, so the meters-per-anchor
    // budget stays proportional to the baked SH resolution regardless of
    // `--probe-spacing` or `fog_step_size`. `cell_size` is a per-axis
    // world-space length (matches `probe_spacing_meters` on the host); taking
    // the minimum component is the conservative choice for anisotropic grids.
    //
    // Default-case sanity: cell_size = 1.0m, step = 0.5m → strides of 1m, 2m
    // and 4m (2, 4 and 8 steps) by distance band.
    let cell_min = min(min(sh_grid.cell_size.x, sh_grid.cell_size.y), sh_grid.cell_size.z);
    let sh_anchors = sh_lattice(start_t + step * ray_jitter, cell_min, step);
    let sh_iso_direction = vec3<f32>(0.0, 1.0, 0.0);
    let sh_view_direction = -ray.direction;
    // The held segment: its index, the ray distances its two reads were taken
    // at, and the reads. Purely a cache of what the lattice gives for
    // `sh_held_segment`, kept across sub-intervals. Scalar locals (no array, no
    // callee pointer) so they stay in registers and never hit the Metal
    // private-memory trap. -2 holds nothing and is adjacent to no segment.
    var sh_held_segment: f32 = -2.0;
    var sh_lo_t: f32 = 0.0;
    var sh_hi_t: f32 = 0.0;
    var sh_iso_lo: vec3<f32> = vec3<f32>(0.0);
    var sh_iso_hi: vec3<f32> = vec3<f32>(0.0);
    var sh_dir_lo: vec3<f32> = vec3<f32>(0.0);
    var sh_dir_hi: vec3<f32> = vec3<f32>(0.0);

    for (var ui: u32 = 0u; ui < union_count; ui = ui + 1u) {
        if transmittance < 0.01 { break; }
        if step_count >= max_steps { break; }

        let sub_enter = union_enter[ui];
        let sub_exit = union_exit[ui];
        // Offset the first step inside the sub-interval by a per-pixel fraction
        // of one step (`ray_jitter` in [0, 1)). A constant offset would leave
        // every ray on the same `t` grid (concentric-ring artifact); the
        // per-pixel offset staggers the grid so neighboring pixels' integration
        // errors no longer align into shells. Bounded to [0, step), so the
        // first sample stays within the first step of the sub-interval — no
        // skipped or double-counted boundary interval.
        var t = sub_enter + step * ray_jitter;

        loop {
            if t >= sub_exit { break; }
            if transmittance < 0.01 { break; }
            if step_count >= max_steps { break; }
            step_count = step_count + 1u;

            let pos = ray.origin + ray.direction * t;

            // Inlined per-step volume sampling (Metal/Apple Silicon constraint).
            // A callee taking `ptr<function, array<...>>` for the per-ray
            // active-volume index list cannot be register-promoted on Metal —
            // the array spills to device-private memory, replacing well-coalesced
            // storage-buffer reads with poorly-coalesced private reads. Keeping the
            // body inline keeps the index array in registers/local scope.
            // Iterates only volumes whose AABB the ray crosses
            // (`raw_idx[0..raw_count]`, a strict subset of `fog.active_count`),
            // reading each volume from the storage buffer with coalesced loads.
            var vs_density: f32 = 0.0;
            var vs_glow: f32 = 0.0;
            // Density-weighted tint and saturation accumulated over overlapping volumes.
            // Divided by vs_density after the loop to get the blended value.
            var vs_tint_accum: vec3<f32> = vec3<f32>(0.0);
            var vs_sat_accum: f32 = 0.0;
            // min_brightness and light_range use the same density-weighted blend
            // as tint/saturation: accumulated proportionally to each volume's density
            // contribution, then divided by total density after the loop.
            var vs_min_brightness_accum: f32 = 0.0;
            var vs_light_range_accum: f32 = 0.0;
            var vs_aniso_accum: f32 = 0.0;
            var vs_ambient_scatter_accum: f32 = 0.0;
            for (var rk: u32 = 0u; rk < raw_count; rk = rk + 1u) {
                let v = fog_volumes[raw_idx[rk]];
                // AABB still gates entry — the slab-clip prologue narrowed the
                // ray-vs-volume box, but a step inside the union envelope can
                // still fall outside an individual volume's box.
                if pos.x < v.min.x || pos.y < v.min.y || pos.z < v.min.z {
                    continue;
                }
                if pos.x > v.max_v.x || pos.y > v.max_v.y || pos.z > v.max_v.z {
                    continue;
                }

                var fade: f32;

                if v.plane_count > 0u {
                    // Primitive path: convex brush bounded by `plane_count`
                    // half-spaces. `min_signed_dist` is the signed distance to
                    // the nearest face boundary — positive inside, negative
                    // outside. We iterate every plane (no early-exit) so the
                    // same value drives both the inside test and the
                    // edge-softness fade.
                    var min_signed_dist: f32 = 1.0e30;
                    for (var pi: u32 = 0u; pi < v.plane_count; pi = pi + 1u) {
                        let p = fog_planes[v.plane_offset + pi];
                        min_signed_dist = min(min_signed_dist, p.w - dot(pos, p.xyz));
                    }
                    if min_signed_dist < 0.0 {
                        continue;
                    }
                    // Strict `> 0.0` guard avoids divide-by-zero: when
                    // edge_softness == 0 the volume is a hard cutoff — full
                    // density inside, no fade band.
                    fade = select(1.0, saturate(min_signed_dist / v.edge_softness), v.edge_softness > 0.0);
                } else {
                    if v.shape_mode > 0.5 {
                        // Ellipsoid path: normalize the offset by per-axis
                        // half-extents so |rel * inv_half_ext| == 1 traces
                        // the ellipsoid surface.
                        let rel = pos - v.center;
                        let d = rel * v.inv_half_ext;
                        let ellipsoid_t2 = saturate(dot(d, d));
                        let radial_inv = 1.0 - ellipsoid_t2;
                        if v.radial_falloff <= 0.0 {
                            fade = 1.0;
                        } else {
                            fade = pow(max(radial_inv, 1.0e-6), v.radial_falloff);
                        }
                    } else {
                        // Semantic path: AABB-only membership with a centered
                        // radial fade shaped by `radial_falloff` (`fog_lamp`
                        // sphere, `fog_tube` capsule).
                        let radial_t = clamp(length(pos - v.center) / max(v.half_diag, 1.0e-6), 0.0, 1.0);
                        let radial_inv = 1.0 - radial_t;
                        // Guard against pow(0,0) NaN: clamp base away from
                        // zero. `pow` is only reached when radial_falloff > 0
                        // (wave-uniform branch).
                        if v.radial_falloff <= 0.0 {
                            fade = 1.0;
                        } else {
                            fade = pow(max(radial_inv, 1.0e-6), v.radial_falloff);
                        }
                    }
                }

                let contrib = v.density * fade;
                vs_density = vs_density + contrib;
                vs_glow = max(vs_glow, v.glow);
                vs_tint_accum = vs_tint_accum + contrib * v.tint;
                vs_sat_accum = vs_sat_accum + contrib * v.saturation;
                vs_min_brightness_accum = vs_min_brightness_accum + contrib * v.min_brightness;
                vs_light_range_accum = vs_light_range_accum + contrib * v.light_range;
                vs_aniso_accum = vs_aniso_accum + contrib * v.anisotropy;
                vs_ambient_scatter_accum = vs_ambient_scatter_accum + contrib * v.ambient_scatter;
            }

            if vs_density > 0.0 {
                // Normalize density-weighted tint and saturation.
                let inv_density = 1.0 / vs_density;
                let vs_tint = vs_tint_accum * inv_density;
                let vs_saturation = vs_sat_accum * inv_density;
                let vs_min_brightness = vs_min_brightness_accum * inv_density;
                let vs_light_range = vs_light_range_accum * inv_density;
                let vs_anisotropy = clamp(vs_aniso_accum * inv_density, 0.0, HG_MAX_G);
                let vs_ambient_scatter = vs_ambient_scatter_accum * inv_density;

                // Glow weight for this step.
                let weight = vs_density * vs_glow * step;

                // Accumulate all light contributions for this step into a local
                // color, then apply saturation and tint before folding into accum.
                var step_scatter: vec3<f32> = vec3<f32>(0.0);

                // Bracket this step on the anchor lattice, straight from `t`.
                // In unbroken fog a step crosses at most one anchor, so the
                // segment is the held one or the next, and the next costs one
                // read: the held `hi` is its `lo`. At the ray's first fogged
                // step, or after a stretch without density, it may be neither,
                // and both ends are read. So may a band whose stride is floored
                // to exactly one step: accumulated `t` can round to either side
                // of an anchor and skip a segment, costing a second read on
                // that step with no change in value. At most two reads per
                // step.
                //
                // `hi` is clamped to `ray.max_t`: everything before the first
                // opaque surface is empty space with valid SH probes, but a
                // read past `max_t` lands in solid geometry where every corner
                // is in-wall and the SH helper returns 0 — interpolating toward
                // that zero drags the fog ambient to black before any surface.
                // `lo` needs no clamp: it is at or before `t`.
                let sh_segment = sh_lattice_segment(sh_anchors, t);
                if sh_segment != sh_held_segment {
                    let sh_segment_lo_t = sh_lattice_point(sh_anchors, sh_segment);
                    let sh_segment_hi_t = min(sh_lattice_point(sh_anchors, sh_segment + 1.0), ray.max_t);
                    if sh_segment == sh_held_segment + 1.0 {
                        sh_iso_lo = sh_iso_hi;
                        sh_dir_lo = sh_dir_hi;
                    } else {
                        let sh_lo = sample_sh_fog_dual(ray.origin + ray.direction * sh_segment_lo_t, sh_iso_direction, sh_view_direction);
                        sh_iso_lo = sh_lo.a;
                        sh_dir_lo = sh_lo.b;
                    }
                    let sh_hi = sample_sh_fog_dual(ray.origin + ray.direction * sh_segment_hi_t, sh_iso_direction, sh_view_direction);
                    sh_iso_hi = sh_hi.a;
                    sh_dir_hi = sh_hi.b;
                    sh_held_segment = sh_segment;
                    sh_lo_t = sh_segment_lo_t;
                    sh_hi_t = sh_segment_hi_t;
                }
                let sh_frac = sh_segment_fraction(t, sh_lo_t, sh_hi_t);
                let cached_sh_iso = mix(sh_iso_lo, sh_iso_hi, sh_frac);
                let cached_sh_dir = mix(sh_dir_lo, sh_dir_hi, sh_frac);
                // The directional read evaluates SH toward -ray.direction, so the
                // HG lobe always points along the view ray (cos_theta == 1) and
                // `fog_directional_sh_weight` collapses to `saturate(g)` for every
                // step. Use that closed form directly to keep the per-step ALU
                // off the phase math.
                let sh_weight = saturate(vs_anisotropy);
                let sh_iso = cached_sh_iso * vs_ambient_scatter;
                let sh_dir = cached_sh_dir * vs_ambient_scatter;
                step_scatter = step_scatter + mix(sh_iso, sh_dir, sh_weight);

                // Dynamic spot beams.
                for (var li: u32 = 0u; li < spot_count; li = li + 1u) {
                    let spot = fog_spots[li];
                    if spot.slot == 0xFFFFFFFFu { continue; }

                    let to_light = spot.position - pos;
                    let dist = length(to_light);
                    if dist > spot.range || dist < 1.0e-4 { continue; }
                    let l = to_light / dist;

                    // Cone test: the stored `direction` is the aim (light → target),
                    // so compare dot(-l, direction) against cos(outer).
                    let cos_aim = dot(-l, spot.direction);
                    if cos_aim < spot.cos_outer { continue; }

                    // Distance falloff (linear — matches FalloffModel::Linear baseline;
                    // beams are aesthetic, subtle differences between falloff models
                    // aren't worth an extra branch here).
                    let atten = clamp(1.0 - dist / (spot.range * vs_light_range), 0.0, 1.0);

                    // Shadow map occlusion.
                    let lit = sample_spot_shadow_pt(
                        spot.slot,
                        pos,
                        light_space_matrices.m[spot.slot],
                    );
                    if lit <= 0.0 { continue; }

                    step_scatter = step_scatter + spot.color * atten * lit;
                }

                // Loop over the CPU-tracked prefix (`fog.point_count`) instead of
                // `arrayLength(&fog_points)` so a frame that uploads zero point
                // lights doesn't re-iterate stale records left in the buffer from
                // a previous frame.
                for (var pi: u32 = 0u; pi < point_count; pi = pi + 1u) {
                    let pt = fog_points[pi];
                    let to_light = pt.position - pos;
                    let dist = length(to_light);
                    if dist > pt.range || dist < 1.0e-4 { continue; }
                    let atten = clamp(1.0 - dist / (pt.range * vs_light_range), 0.0, 1.0);
                    step_scatter = step_scatter + pt.color * atten;
                }

                step_scatter = max(step_scatter, vec3<f32>(vs_min_brightness));

                // Apply saturation: mix luma toward full color.
                // vs_saturation > 1 extrapolates beyond natural color (boosted saturation).
                let luma = dot(step_scatter, vec3<f32>(0.299, 0.587, 0.114));
                step_scatter = mix(vec3<f32>(luma), step_scatter, vs_saturation);
                // Apply tint.
                step_scatter = step_scatter * vs_tint;

                accum = accum + transmittance * weight * step_scatter;

                transmittance = transmittance * exp(-vs_density * step);
            }

            t = t + step;
        }
    }

    textureStore(scatter_output, vec2<i32>(gid.xy), vec4<f32>(accum, 1.0 - transmittance));
}

// Keeps bindings reflected so wgpu does not reject the pipeline. wgpu
// rejects a pipeline when the BindGroupLayout declares a binding that shader
// reflection omits. The fog pass shares group 3 with the forward pipeline
// and group 5's sampler_comparison with forward's shadow pass — both
// layouts must be satisfied even though fog reads depth via textureLoad.
fn _keep_bindings_live() -> f32 {
    let d = anim_descriptors[0];
    let a = anim_samples[0];
    // WGSL dead-code elimination strips bindings that are never referenced.
    // wgpu then rejects the pipeline because the BindGroupLayout declares those
    // bindings but the shader reflection omits them. Touching each binding here
    // keeps it in the reflected interface without affecting rendering output.
    _ = textureSampleCompareLevel(spot_shadow_depth, spot_shadow_compare, vec2<f32>(0.0), 0, 0.0);
    return d.period + a;
}
