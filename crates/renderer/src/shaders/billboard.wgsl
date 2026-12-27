// Billboard sprite pass: camera-facing quads for env_smoke_emitter entities,
// lit by the full lighting stack (ambient floor, SH ambient, normal-free baked
// direct scatter, static specular via the chunk light list, and dynamic direct
// diffuse). Isotropic collections keep static specular per vertex; NORMAL-slot
// shimmer collections reconstruct it per fragment. Additive sprites (`fs_main`)
// test depth and write none; cutout ones (`fs_cutout`) cut at half alpha and
// write it.
//
// See: context/lib/rendering_pipeline.md §7.4

// --- Group 0: camera uniforms (shared with forward pass) ---
// Shares the forward pass's group-0 uniform buffer. The billboard path reads
// `view_proj`, `camera_position`, `light_term_mask`, `light_count`, `indirect_scale`, and
// the dynamic-direct tail (`direct_scale` / `has_scatter`); the rest are declared
// so the field offsets line up with the Rust `Uniforms` writer (a 4-way byte
// contract: Rust writer + forward.wgsl + billboard.wgsl + wireframe.wgsl).
struct Uniforms {
    view_proj: mat4x4<f32>,
    camera_position: vec3<f32>,
    ambient_floor: f32,
    light_count: u32,
    time: f32,
    light_term_mask: u32,
    indirect_scale: f32,
    sdf_shadow_flags: u32,
    sdf_shadow_mode: u32,
    sdf_force_visibility_one: u32,
    // --- dynamic-direct tail (baked-static-direct-sh Task 6) ---
    // Multiplies the baked direct scatter term (0..1).
    direct_scale: f32,
    // Load-fixed scatter mode: 0 unavailable (no baked direct on billboards),
    // 1 static base, 2 composed animated.
    has_scatter: u32,
    // Bit 0 says a baked DIRECT SH section is present; bits 1..31 carry the
    // raw section-45 AnimatedBakedLights tail count. Not read here.
    has_direct: u32,
    // Dynamic tier, then mover-only animated-baked tail, then promoted static.
    // Billboards read only the dynamic prefix (`light_count`); promoted lights
    // reach them through scatter.
    total_light_count: u32,
    // `spec_shadowmask_flags` in forward.wgsl (offset 124..128), inert
    // here so the shared group-0 Uniforms layout remains 128 bytes.
    _spec_shadowmask_flags_inert: u32,
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;


// --- Group 1: sprite-frame texture array + sampler ---
@group(1) @binding(0) var sprite_texture: texture_2d_array<f32>;
@group(1) @binding(1) var sprite_sampler: sampler;
// Optional sprite-PRM slots. The renderer binds shared neutral D2-array views
// when a collection is not shimmer, so the bind-group contract stays fixed.
@group(1) @binding(3) var sprite_specular: texture_2d_array<f32>;
@group(1) @binding(4) var sprite_normal: texture_2d_array<f32>;

// --- Group 2: dynamic lights, spec-only buffer, chunk grid (shared with forward) ---
struct GpuLight {
    position_and_type: vec4<f32>,
    color_and_falloff_model: vec4<f32>,
    direction_and_range: vec4<f32>,
    cone_angles_and_pad: vec4<f32>,
};

@group(2) @binding(0) var<storage, read> lights: array<GpuLight>;
@group(2) @binding(1) var<storage, read> light_influence: array<vec4<f32>>;

struct SpecLight {
    position_and_range: vec4<f32>,
    color_and_pad: vec4<f32>, // xyz = color × intensity, w = sdf flag (>0.5 ⇒ _shadow_type sdf)
    // xyz = normalized aim (spot cone, or a directional light's direction),
    // w = light type (0 point, 1 spot, 2 directional).
    cone_dir_and_type: vec4<f32>,
    // x = cos(inner), y = cos(outer), z = unused, w = falloff model.
    // Non-spot lights carry 1/-1 in x/y.
    cone_cos: vec4<f32>,
};
@group(2) @binding(2) var<storage, read> spec_lights: array<SpecLight>;

struct ChunkGridInfo {
    grid_origin: vec3<f32>,
    cell_size: f32,
    dims: vec3<u32>,
    has_chunk_grid: u32,
};
@group(2) @binding(3) var<uniform> chunk_grid: ChunkGridInfo;
@group(2) @binding(4) var<storage, read> chunk_offsets: array<vec2<u32>>;
@group(2) @binding(5) var<storage, read> chunk_indices: array<u32>;

// --- Group 3: octahedral irradiance atlas (shared with forward) ---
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
};

@group(3) @binding(1) var sh_total_atlas: texture_2d_array<f32>;
@group(3) @binding(2) var sh_atlas_sampler: sampler;
@group(3) @binding(10) var<uniform> sh_grid: ShGridInfo;

// Animated-layer bindings must exist in the bind group layout so we can reuse
// the same group 3 bind group as the forward pass. Billboard does not evaluate
// these descriptor/sample buffers directly; it samples the pre-composed atlas
// per vertex, so the bindings are declared but never read here.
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
};
@group(3) @binding(11) var<storage, read> anim_descriptors: array<AnimationDescriptor>;
@group(3) @binding(12) var<storage, read> anim_samples: array<f32>;
// Depth moments are consumed by billboard's depth-aware indirect sampler. The
// path deliberately skips backface rejection because sprites have no stable
// geometric surface normal.
@group(3) @binding(14) var sh_depth_moments: texture_3d<u32>;
// Per-direction depth tiles (id 59); a tiled probe's moment G names its tile.
@group(3) @binding(18) var sh_depth_tiles: texture_2d<f32>;
// Normal-free static direct-scatter volume: a billboard's only baked direct.
// Static-only maps bind section 47; animated maps bind the section-48 compose
// result; unavailable maps bind a 1×1×1 dummy that is never read. Vertex-only
// by layout contract. The shared group's direct SH atlas (binding 15) is not
// declared: a billboard never reads it.
@group(3) @binding(17) var billboard_direct_scatter: texture_3d<f32>;

// --- Group 6: sprite instance storage buffer ---
// `render-cpu` `SPRITE_INSTANCE_MEMBERS` states what each member packs.
struct SpriteInstance {
    position_xy: vec2<f32>,
    position_z: f32,
    // Metres across.
    size: f32,
    // Half floats: red and green, then blue and emissive strength.
    color_emissive: vec2<u32>,
    // Half floats: the stretch vector. The last 16 bits are the rotation.
    stretch_rotation: vec2<u32>,
    // Opacity in the low 16 bits, the frame's array layer in the high.
    opacity_frame: u32,
    // Scatter bias, flags and noise seed.
    look: u32,
};
@group(6) @binding(0) var<storage, read> sprites: array<SpriteInstance>;

// --- Per-draw push: highlight and material classification ---
// A single uniform buffer carrying per-collection draw parameters. Lives in
// group 1 binding 2 so it rides with the sprite sheet bind group; a separate
// group would burn a bind group slot we don't have spare.
struct SpriteDrawParams {
    spec_intensity: f32,
    // Static-specular Blinn-Phong exponent.
    spec_exponent: f32,
    // 1.0 where the collection has a NORMAL slot, else 0.0.
    shimmer: f32,
    pad: f32,
};
@group(1) @binding(2) var<uniform> draw_params: SpriteDrawParams;

// --- Vertex input / output ---

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) world_position: vec3<f32>,
    @location(2) opacity: f32,
    // Per-vertex lighting: ambient floor + SH indirect + baked direct scatter +
    // isotropic SDF static specular + dynamic-direct diffuse. Shimmer
    // adds its normal-mapped static-specular lobe in `sprite_surface` instead.
    // Every lighting input derives from the sprite center
    // (`world_position`, identical at all four quad corners) and the
    // camera-facing `N = V`, so this term is constant across the quad —
    // interpolation reproduces the corner value exactly. `sprite_surface` samples the
    // sprite material and adds the shimmer-only static-specular lobe.
    @location(3) lighting: vec3<f32>,
    // Integer texture-array layer; flat interpolation keeps all fragments of a
    // quad on its instance's frame.
    @location(4) @interpolate(flat) frame_idx: u32,
    // Per-instance rotation must not interpolate across the two triangles;
    // fragment shimmer rotates its camera-facing tangent frame by this angle.
    @location(5) @interpolate(flat) rotation: f32,
    // The sprite's colour, and in alpha its emissive strength.
    @location(6) @interpolate(flat) color_emissive: vec4<f32>,
};

// Radians in one step of an instance's packed rotation.
const SPRITE_ROTATION_STEP: f32 = 6.283185307179586 / 65536.0;

// Corner lookup table: the vertex shader expands each sprite into two triangles
// (6 vertices), with corners indexed by `lookup[vertex_index % 6]` into a
// 4-corner table (TL=0, TR=1, BL=2, BR=3).
//
// WGSL lacks compile-time `array<u32, 6>(…)` in global const in every version,
// so we use a runtime select chain inside the shader.
fn corner_for_vertex(v: u32) -> u32 {
    // lookup = [0, 1, 2, 2, 1, 3]
    let idx = v % 6u;
    var corner: u32 = 0u;
    if idx == 0u { corner = 0u; }
    else if idx == 1u { corner = 1u; }
    else if idx == 2u { corner = 2u; }
    else if idx == 3u { corner = 2u; }
    else if idx == 4u { corner = 1u; }
    else { corner = 3u; }
    return corner;
}

// Return (offset_x, offset_y, uv_x, uv_y) for a given corner index 0..3.
//   TL = (-1,  1, 0, 0)
//   TR = ( 1,  1, 1, 0)
//   BL = (-1, -1, 0, 1)
//   BR = ( 1, -1, 1, 1)
fn corner_data(c: u32) -> vec4<f32> {
    if c == 0u { return vec4<f32>(-1.0,  1.0, 0.0, 0.0); }
    if c == 1u { return vec4<f32>( 1.0,  1.0, 1.0, 0.0); }
    if c == 2u { return vec4<f32>(-1.0, -1.0, 0.0, 1.0); }
    return vec4<f32>( 1.0, -1.0, 1.0, 1.0);
}

// Recover the view-space right and up vectors from the view-projection matrix.
// The view matrix's basis vectors are row-0 (right) and row-1 (up) of the view
// matrix; with a perspective projection the view_proj's first two rows include
// the x/y projection scales, so we normalize to get unit basis directions.
fn camera_right_up(vp: mat4x4<f32>) -> mat2x3<f32> {
    // view_proj column-major; rows are (vp[0][0], vp[1][0], vp[2][0], vp[3][0]).
    let r = normalize(vec3<f32>(vp[0][0], vp[1][0], vp[2][0]));
    let u = normalize(vec3<f32>(vp[0][1], vp[1][1], vp[2][1]));
    return mat2x3<f32>(r, u);
}

// Mirrors `SPEC_LIGHT_SDF_FLAG` from the CPU-side SpecLight packer. Scatter
// replaces static-light-map direct transport only; SDF static lights remain on
// their existing spec_lights path because section 47 does not bake them.
fn spec_light_is_sdf(sl: SpecLight) -> bool {
    return sl.color_and_pad.w > 0.5;
}

@vertex
fn vs_main(@builtin(vertex_index) vidx: u32) -> VertexOutput {
    let sprite_index = vidx / 6u;
    let corner = corner_for_vertex(vidx);
    let cd = corner_data(corner);

    let inst = sprites[sprite_index];
    let sprite_pos = vec3<f32>(inst.position_xy, inst.position_z);
    let rotation = f32(inst.stretch_rotation.y >> 16u) * SPRITE_ROTATION_STEP;

    // Camera-facing basis from the view matrix.
    let basis = camera_right_up(uniforms.view_proj);
    let right = basis[0];
    let up = basis[1];

    // Rotate the corner offset in the camera plane.
    let cs = cos(rotation);
    let sn = sin(rotation);
    let rx = cd.x * cs - cd.y * sn;
    let ry = cd.x * sn + cd.y * cs;

    let half = inst.size * 0.5;
    let world_pos = sprite_pos + right * (rx * half) + up * (ry * half);

    // Per-vertex lighting, at the sprite center (`sprite_pos`). SH indirect and
    // isotropic static specular use the camera-facing normal `N = V`. Shimmer
    // skips this static-specular loop and evaluates it per fragment from the
    // normal-map tangent frame. The scatter baked direct and runtime-direct
    // terms are normal-free. The SH reads use
    // `textureSampleLevel`/`textureLoad` and the loops
    // use only arithmetic / buffer reads (no implicit derivatives), all valid in
    // the vertex stage. Loop control flow stays uniform: every iteration count
    // (`chunk_count`, `light_count`) is a uniform value and every `continue`/
    // `break` predicate is uniform here because the loops run over the
    // per-sprite center, identical across the (single) invocation's data.
    let V = normalize(uniforms.camera_position - sprite_pos);
    let N = V;
    const LIGHT_TERM_AMBIENT_FLOOR: u32 = 0x01u;
    const LIGHT_TERM_BAKED_DIRECT_STATIC: u32 = 0x08u;
    const LIGHT_TERM_BAKED_DIRECT_ANIMATED: u32 = 0x10u;
    const SCATTER_MODE_COMPOSED_ANIMATED: u32 = 2u;
    const LIGHT_TERM_DYNAMIC_DIRECT: u32 = 0x20u;
    const LIGHT_TERM_SPECULAR: u32 = 0x40u;
    let light_terms = uniforms.light_term_mask;
    let use_ambient_floor = (light_terms & LIGHT_TERM_AMBIENT_FLOOR) != 0u;
    let use_baked_direct_static = (light_terms & LIGHT_TERM_BAKED_DIRECT_STATIC) != 0u;
    let use_baked_direct_animated = (light_terms & LIGHT_TERM_BAKED_DIRECT_ANIMATED) != 0u;
    let use_baked_direct_scatter = use_baked_direct_static
        || (uniforms.has_scatter == SCATTER_MODE_COMPOSED_ANIMATED && use_baked_direct_animated);
    let use_dynamic_direct = (light_terms & LIGHT_TERM_DYNAMIC_DIRECT) != 0u;
    let use_specular = (light_terms & LIGHT_TERM_SPECULAR) != 0u;

    let sh_ambient = sample_sh_indirect(sprite_pos, N) * uniforms.indirect_scale;
    // Scatter is the only baked direct a billboard reads: the static-light-map
    // transport, normal-free and with no promotion subtraction, so promoted
    // static records never enter the runtime light loop. A level without a
    // usable scatter volume (`has_scatter == 0`) binds a dummy that is never
    // read: its billboards take no baked direct. Static SDF lights remain in
    // the spec_lights loop below.
    var direct_scatter = vec3<f32>(0.0);
    if uniforms.has_scatter != 0u {
        if use_baked_direct_scatter {
            direct_scatter = uniforms.direct_scale * sample_billboard_direct_scatter(sprite_pos);
        }
    }
    let sh_lighting = sh_ambient + direct_scatter;

    // Static specular via the chunk light list, hoisted from the fragment
    // stage. Evaluated at the sprite center `sprite_pos`. Only SDF records:
    // scatter carries the static-light-map lights' direct transport.
    //
    // Chunk-list fallback: when `has_chunk_grid == 0` (no chunk index built),
    // fall back to SH + dynamic only. Iterating the full spec buffer here would
    // be expensive and the spec contribution is a "gravy" term — the acceptance
    // gate only requires no panic / no black sprites in the fallback, which the
    // early-skip delivers.
    var static_specular = vec3<f32>(0.0);
    let spec_int = max(draw_params.spec_intensity, 0.0);
    if use_specular && draw_params.shimmer == 0.0
        && chunk_grid.has_chunk_grid != 0u && spec_int > 0.0 {
        let local = sprite_pos - chunk_grid.grid_origin;
        let cell = vec3<i32>(floor(local / max(chunk_grid.cell_size, 1.0e-6)));
        let dims = vec3<i32>(chunk_grid.dims);
        if all(cell >= vec3<i32>(0)) && all(cell < dims) {
            let ci = u32(cell.z) * chunk_grid.dims.x * chunk_grid.dims.y
                   + u32(cell.y) * chunk_grid.dims.x
                   + u32(cell.x);
            let pair = chunk_offsets[ci];
            let chunk_offset = pair.x;
            let chunk_count = pair.y;
            for (var j: u32 = 0u; j < chunk_count; j = j + 1u) {
                let light_idx = chunk_indices[chunk_offset + j];
                let sl = spec_lights[light_idx];
                if !spec_light_is_sdf(sl) {
                    continue;
                }
                let to_light = sl.position_and_range.xyz - sprite_pos;
                let dist = length(to_light);
                let range = sl.position_and_range.w;
                if range > 0.0 && dist > range {
                    continue;
                }
                let L = to_light / max(dist, 0.0001);
                let atten = select(1.0, max(1.0 - dist / max(range, 0.001), 0.0), range > 0.0);
                let cone = cone_attenuation_cos(L, billboard_cone_aim(sl), sl.cone_cos.x, sl.cone_cos.y);
                let contribution = blinn_phong(
                    L,
                    V,
                    N,
                    sl.color_and_pad.xyz,
                    draw_params.spec_exponent,
                    spec_int,
                ) * (atten * cone);
                static_specular = static_specular + contribution;
            }
        }
    }

    // Dynamic direct (diffuse only — sharp specular highlights on billboards
    // read as artifact), over the dynamic prefix only. Scatter's baked
    // transport already carries every promoted static and animated light at
    // full weight, so their appended runtime records never enter this loop.
    var dynamic_diffuse = vec3<f32>(0.0);
    if use_dynamic_direct {
        for (var i: u32 = 0u; i < uniforms.light_count; i = i + 1u) {
            dynamic_diffuse = dynamic_diffuse + billboard_direct_light(i, sprite_pos);
        }
    }

    // Fold the SH term together with the static-specular and dynamic-diffuse
    // terms into the single interpolated lighting output. The ambient floor is a
    // constant additive fill mirroring forward.wgsl's `total_light =
    // vec3(ambient_floor) + ...` (rendering_pipeline.md §4). The fragment
    // multiplies this by sprite albedo·opacity·alpha, so the floor lifts only
    // lit sprite texels — it adds no full-screen haze.
    let ambient_floor = select(0.0, uniforms.ambient_floor, use_ambient_floor);
    let lighting = vec3<f32>(ambient_floor) + sh_lighting + static_specular + dynamic_diffuse;

    var out: VertexOutput;
    out.clip_position = uniforms.view_proj * vec4<f32>(world_pos, 1.0);
    // Each frame is one texture-array layer, so the UV spans its own art.
    out.uv = vec2<f32>(cd.z, cd.w);
    out.world_position = sprite_pos;
    out.opacity = f32(inst.opacity_frame & 0xffffu) / 65535.0;
    out.lighting = lighting;
    out.frame_idx = inst.opacity_frame >> 16u;
    out.rotation = rotation;
    out.color_emissive = vec4<f32>(
        unpack2x16float(inst.color_emissive.x),
        unpack2x16float(inst.color_emissive.y),
    );
    return out;
}

// --- Lighting helpers (copy of subset of forward.wgsl) ---

// Crisp texel snapping (copy of forward.wgsl `sample_post_retro`). Converts UV
// to texel space, snaps toward the nearest texel center, and antialiases only
// the seam between texels across an `fwidth`-wide band. Samples through the
// hardware linear sampler via `textureSampleGrad`, passing the ORIGINAL
// (unwarped) derivatives so mip/aniso footprint selection tracks the true
// screen-space pixel footprint. `textureDimensions` on the array returns the
// width and height of one layer, which are the selected frame's true texel
// dimensions.
fn sample_post_retro(tex: texture_2d_array<f32>, samp: sampler, uv: vec2<f32>, layer: u32,
                     ddx: vec2<f32>, ddy: vec2<f32>) -> vec4<f32> {
    let dims = vec2<f32>(textureDimensions(tex, 0));
    let uv_tex = uv * dims;
    let seam = floor(uv_tex + 0.5);
    // Floor the seam-width divisor: a fragment with constant UV (edge-on face or
    // vanishing derivatives) gives fwidth == 0; clamp() does not sanitize the
    // resulting NaN/Inf reliably in WGSL.
    let seam_width = max(fwidth(uv_tex), vec2<f32>(1.0e-6));
    let aa = clamp((uv_tex - seam) / seam_width, vec2(-0.5), vec2(0.5));
    let uv_recon = (seam + aa) / dims;
    // Pass the ORIGINAL derivatives, not derivatives of `uv_recon`. The warp
    // only shifts the sample point; mip selection and the aniso footprint must
    // track the true screen-space pixel footprint. Derivatives of the warped UV
    // collapse the footprint at seams and break mip/aniso selection.
    return textureSampleGrad(tex, samp, uv_recon, i32(layer), ddx, ddy);
}

fn blinn_phong(L: vec3<f32>, V: vec3<f32>, N: vec3<f32>,
               color: vec3<f32>, spec_exp: f32, spec_int: f32) -> vec3<f32> {
    let H = normalize(L + V);
    let NdH = max(dot(N, H), 0.0);
    return color * pow(NdH, spec_exp) * spec_int;
}

// One dynamic light on a sprite: influence, range and cone rejection, and no
// Lambert cosine. A sprite has no surface normal to face a light with.
fn billboard_direct_light(light_idx: u32, sprite_pos: vec3<f32>) -> vec3<f32> {
    let influence = light_influence[light_idx];
    let inf_radius = influence.w;
    if inf_radius <= 1.0e30 {
        let dd = sprite_pos - influence.xyz;
        if dot(dd, dd) > inf_radius * inf_radius {
            return vec3<f32>(0.0);
        }
    }

    let light = lights[light_idx];
    let light_type = bitcast<u32>(light.position_and_type.w);
    let falloff_model = bitcast<u32>(light.color_and_falloff_model.w);
    var attenuation: f32;
    switch light_type {
        case 0u: {
            let dist = length(light.position_and_type.xyz - sprite_pos);
            attenuation = falloff(dist, light.direction_and_range.w, falloff_model);
        }
        case 1u: {
            let to_light = light.position_and_type.xyz - sprite_pos;
            let dist = length(to_light);
            let L = to_light / max(dist, 0.0001);
            let dist_falloff = falloff(dist, light.direction_and_range.w, falloff_model);
            let cone = cone_attenuation(
                L,
                light.direction_and_range.xyz,
                light.cone_angles_and_pad.x,
                light.cone_angles_and_pad.y,
            );
            attenuation = dist_falloff * cone;
        }
        default: {
            attenuation = 1.0;
        }
    }
    return light.color_and_falloff_model.xyz * attenuation;
}

fn falloff(distance: f32, range: f32, model: u32) -> f32 {
    let r = max(range, 0.001);
    switch model {
        case 0u: { return max(1.0 - distance / r, 0.0); }
        case 1u: { return (1.0 / max(distance, 0.001)) * max(1.0 - distance / r, 0.0); }
        case 2u: {
            let d2 = max(distance * distance, 0.001);
            return (1.0 / d2) * max(1.0 - distance / r, 0.0);
        }
        default: { return 0.0; }
    }
}

fn cone_attenuation(L: vec3<f32>, aim: vec3<f32>, inner_angle: f32, outer_angle: f32) -> f32 {
    let cos_angle = dot(-L, aim);
    let cos_inner = cos(inner_angle);
    let cos_outer = cos(outer_angle);
    return smoothstep(cos_outer, cos_inner, cos_angle);
}

// Cone falloff from pre-baked cos cutoffs (static `SpecLight` path). Non-spot
// lights pack cos_inner = 1, cos_outer = -1 so this returns 1.0 everywhere.
fn cone_attenuation_cos(L: vec3<f32>, aim: vec3<f32>, cos_inner: f32, cos_outer: f32) -> f32 {
    let cos_angle = dot(-L, aim);
    return smoothstep(cos_outer, cos_inner, cos_angle);
}

// Billboard specular places every light at its origin, so a directional
// light keeps the zero aim it always read here; its packed aim is world-only.
fn billboard_cone_aim(sl: SpecLight) -> vec3<f32> {
    return select(sl.cone_dir_and_type.xyz, vec3<f32>(0.0), u32(round(sl.cone_dir_and_type.w)) == 2u);
}

// The depth-aware octahedral irradiance sampler lives in `sh_sample.wgsl`,
// concatenated after this source at pipeline-build time (render/smoke/pass.rs
// `BILLBOARD_SHADER_SOURCE`). Billboard passes `SH_BACKFACE_NONE`: a
// camera-facing sprite has no real surface normal, so validity excludes invalid
// probes and depth visibility attenuates occluded probes; backface rejection
// does not apply.

// Derive the raw grid index / sub-cell fraction and defer the depth-aware
// 8-corner blend to the shared helper. `gi`/`gfrac` clamp the low side to the
// grid origin; the helper owns high-side edge clamping per corner. Billboard
// uses camera-forward (`N = V`) as its normal; with `SH_BACKFACE_NONE`
// the geo-normal arg is unused, so the shading normal fills both slots.
fn sample_sh_indirect(world_pos: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    if sh_grid.has_sh_volume == 0u {
        return vec3<f32>(0.0);
    }
    let cell_coord = (world_pos - sh_grid.grid_origin) /
        max(sh_grid.cell_size, vec3<f32>(1.0e-6));
    // Clamp before deriving the fraction so a sample below the grid origin
    // resolves to clamp-to-edge instead of biasing the blend toward the interior.
    let clamped = max(cell_coord, vec3<f32>(0.0));
    let gi = vec3<u32>(floor(clamped));
    let gfrac = fract(clamped);

    return sample_sh_indirect_corners_depth_aware(
        gi,
        gfrac,
        world_pos,
        normal,
        normal,
        SH_BACKFACE_NONE,
        sh_grid.probe_occlusion != 0u,
    );
}

// Normal-free direct scatter follows the same depth-aware, word-validity-weighted
// 8-corner convention as SH. Its own alpha remains radiance payload; no sprite
// normal is ever supplied or reconstructed.
fn sample_billboard_direct_scatter(world_pos: vec3<f32>) -> vec3<f32> {
    if sh_grid.has_sh_volume == 0u {
        return vec3<f32>(0.0);
    }
    let cell_coord = (world_pos - sh_grid.grid_origin) /
        max(sh_grid.cell_size, vec3<f32>(1.0e-6));
    let clamped = max(cell_coord, vec3<f32>(0.0));
    let gi = vec3<u32>(floor(clamped));
    let gfrac = fract(clamped);
    var sum = vec3<f32>(0.0);
    var weight_sum = 0.0;
    for (var c: u32 = 0u; c < 8u; c = c + 1u) {
        let corner = sh_corner_offset(c);
        let idx = sh_corner_index(gi, corner);
        let sample = textureLoad(billboard_direct_scatter, idx, 0);
        let is_valid = sh_probe_indirection(idx).valid;
        let weight = sh_probe_weight(
            idx,
            corner,
            gfrac,
            world_pos,
            vec3<f32>(0.0),
            is_valid,
            SH_BACKFACE_NONE,
            true,
            sh_grid.probe_occlusion != 0u,
        );
        sum = sum + weight * max(sample.rgb, vec3<f32>(0.0));
        weight_sum = weight_sum + weight;
    }
    if (weight_sum < SH_WEIGHT_EPSILON) {
        return vec3<f32>(0.0);
    }
    return sum / weight_sum;
}

// Additive sprites.
@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let surface = sprite_surface(in);
    let alpha = surface.albedo.a;
    let lighting = in.lighting + surface.highlight;
    let lit_rgb = surface.albedo.rgb * lighting * in.opacity;
    // Emissive is self-only: it intentionally does not use LightTermMask.
    let emissive_rgb = surface.albedo.rgb * in.color_emissive.a * in.opacity;
    // Alpha channel is used as the additive blend factor; driver expects
    // straight color. The pipeline's blend state is set to additive
    // (src=ONE, dst=ONE) so the alpha here is not consumed for blending.
    return vec4<f32>((lit_rgb + emissive_rgb) * alpha, alpha * in.opacity);
}

// Cutout sprites: the art's covering half, opaque.
const SPRITE_CUT_ALPHA: f32 = 0.5;

struct CutoutColour {
    // The sprite with its highlight left out.
    base: vec3<f32>,
    highlight: vec3<f32>,
};

fn cutout_colour(in: VertexOutput) -> CutoutColour {
    let surface = sprite_surface(in);
    if surface.albedo.a < SPRITE_CUT_ALPHA {
        discard;
    }
    let base = surface.albedo.rgb * (in.lighting + vec3<f32>(in.color_emissive.a));
    return CutoutColour(base, surface.albedo.rgb * surface.highlight);
}

@fragment
fn fs_cutout(in: VertexOutput) -> @location(0) vec4<f32> {
    let colour = cutout_colour(in);
    return vec4<f32>(colour.base + colour.highlight, 1.0);
}

struct CutoutOutputs {
    @location(0) colour: vec4<f32>,
    @location(1) highlight_free: vec4<f32>,
};

// On a frame that runs the glossy floor layer, which reflects the
// highlight-free colour.
@fragment
fn fs_cutout_highlight_free(in: VertexOutput) -> CutoutOutputs {
    let colour = cutout_colour(in);
    return CutoutOutputs(
        vec4<f32>(colour.base + colour.highlight, 1.0),
        vec4<f32>(colour.base, 1.0),
    );
}

struct SpriteSurface {
    // The art's texel in the sprite's own colour, and the art's alpha.
    albedo: vec4<f32>,
    // A shimmer collection's static-specular light; zero for the others.
    highlight: vec3<f32>,
};

fn sprite_surface(in: VertexOutput) -> SpriteSurface {
    // Derivatives of the unwarped UV, computed in uniform control flow (WGSL
    // requirement) so they can feed `textureSampleGrad` inside `sample_post_retro`.
    let ddx = dpdx(in.uv);
    let ddy = dpdy(in.uv);
    let sprite_sample = sample_post_retro(
        sprite_texture,
        sprite_sampler,
        in.uv,
        in.frame_idx,
        ddx,
        ddy,
    );

    // Isotropic collections keep the complete static-specular term in the
    // vertex result. Shimmer collections skip that vertex loop and calculate
    // exactly one static-specular term here from their per-texel normal/mask.
    var shimmer_specular = vec3<f32>(0.0);
    if draw_params.shimmer != 0.0 {
        let normal_sample = sample_post_retro(
            sprite_normal,
            sprite_sampler,
            in.uv,
            in.frame_idx,
            ddx,
            ddy,
        );
        // Inline BC5 decode: reconstruct tangent-space +Z from RG. Do not use
        // the world material helper because its 2D sampler/input contract does
        // not apply to sprite D2-array layers.
        let tangent_xy = normal_sample.rg * 2.0 - vec2<f32>(1.0);
        let tangent_z = sqrt(max(1.0 - dot(tangent_xy, tangent_xy), 0.0));
        let tangent_normal = normalize(vec3<f32>(tangent_xy, tangent_z));

        // Billboards have no authored tangent basis. Rebuild the camera-facing
        // basis and rotate it with the sprite so its normal-map glint spins with
        // the quad. `world_position` intentionally remains the sprite center.
        let camera_basis = camera_right_up(uniforms.view_proj);
        let base_right = camera_basis[0];
        let base_up = camera_basis[1];
        let cs = cos(in.rotation);
        let sn = sin(in.rotation);
        let right = base_right * cs + base_up * sn;
        let up = -base_right * sn + base_up * cs;
        let V = normalize(uniforms.camera_position - in.world_position);
        let N = normalize(
            right * tangent_normal.x + up * tangent_normal.y + V * tangent_normal.z,
        );
        let spec_mask = sample_post_retro(
            sprite_specular,
            sprite_sampler,
            in.uv,
            in.frame_idx,
            ddx,
            ddy,
        ).r;

        const LIGHT_TERM_SPECULAR: u32 = 0x40u;
        let use_specular = (uniforms.light_term_mask & LIGHT_TERM_SPECULAR) != 0u;
        let spec_int = max(draw_params.spec_intensity, 0.0) * spec_mask;
        // Retain every safety guard from the vertex static-specular loop before
        // touching chunk-list buffers. Unlike the isotropic scatter path, do
        // not omit non-SDF records: this view-dependent lobe is not represented
        // in the normal-free scatter volume. Billboard has no static-light
        // shadowmask binding, so this lobe is not static-occlusion-tested.
        if use_specular && chunk_grid.has_chunk_grid != 0u && spec_int > 0.0 {
            let local = in.world_position - chunk_grid.grid_origin;
            let cell = vec3<i32>(floor(local / max(chunk_grid.cell_size, 1.0e-6)));
            let dims = vec3<i32>(chunk_grid.dims);
            if all(cell >= vec3<i32>(0)) && all(cell < dims) {
                let ci = u32(cell.z) * chunk_grid.dims.x * chunk_grid.dims.y
                       + u32(cell.y) * chunk_grid.dims.x
                       + u32(cell.x);
                let pair = chunk_offsets[ci];
                let chunk_offset = pair.x;
                let chunk_count = pair.y;
                for (var j: u32 = 0u; j < chunk_count; j = j + 1u) {
                    let light_idx = chunk_indices[chunk_offset + j];
                    let sl = spec_lights[light_idx];
                    let to_light = sl.position_and_range.xyz - in.world_position;
                    let dist = length(to_light);
                    let range = sl.position_and_range.w;
                    if range > 0.0 && dist > range {
                        continue;
                    }
                    let L = to_light / max(dist, 0.0001);
                    let atten = select(
                        1.0,
                        max(1.0 - dist / max(range, 0.001), 0.0),
                        range > 0.0,
                    );
                    let cone = cone_attenuation_cos(
                        L,
                        billboard_cone_aim(sl),
                        sl.cone_cos.x,
                        sl.cone_cos.y,
                    );
                    shimmer_specular = shimmer_specular + blinn_phong(
                        L,
                        V,
                        N,
                        sl.color_and_pad.xyz,
                        draw_params.spec_exponent,
                        spec_int,
                    ) * (atten * cone);
                }
            }
        }
    }

    let albedo = vec4<f32>(sprite_sample.rgb * in.color_emissive.rgb, sprite_sample.a);
    return SpriteSurface(albedo, shimmer_specular);
}
