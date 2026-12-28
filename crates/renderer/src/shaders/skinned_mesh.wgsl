// Skinned-mesh forward pass — GPU vertex skinning + SH-lit indirect base-color output.
// See: context/lib/rendering_pipeline.md §9
//
// Vertex skinning: each vertex carries 4 joint indices + 4 normalized weights.
// Each joint's matrix is fetched from a SHARED bone-palette storage buffer at
// `base_index + joint`, where `base_index` is this instance's contiguous run
// offset, read from the per-instance SSBO via `@builtin(instance_index)`. The
// blended skin matrix is applied to the bind-pose position, then the
// per-instance model matrix, then the camera view-projection.
//
// Vertex attribute decode (base_uv / normal_oct / tangent_packed) mirrors
// `forward.wgsl` so the skinned stream and world stream share one encoding;
// `gltf_loader.rs` encodes these with the same shared
// `postretro_level_format::octahedral` helper. `oct_decode` is copied verbatim
// from forward.wgsl. `tangent_packed` (location 3) feeds the normal map's TBN.
//
// Material: the world vocabulary through `material_shading.wgsl` (normal map,
// selected-static specular, glow), read by `skinned_mesh_material.wgsl`.
//
// Lighting: SH-lit indirect + baked static direct. The fragment samples the
// material base-color texture (group 1), multiplies it by the baked indirect
// irradiance, and adds the baked static-direct term from the direct atlas at
// group 4 binding 15. One probe walk (`sample_sh_baked`) reads
// both through the same grid/sampler from the group-4 superset. The depth-aware
// octahedral helper from `sh_sample.wgsl` is appended to this source at
// pipeline creation (render/mesh_pass.rs), mirroring how forward.wgsl is
// assembled (render/mod.rs `SHADER_SOURCE`). Group 4 is the `mesh_bind_group`
// SUPERSET (shared SH entries + direct atlas at binding 15 +
// `DynamicDirectParams` uniform at binding 16) — NOT the shared `bind_group`
// the forward/billboard/fog passes hold.
//
// Entities follow the BILLBOARD precedent, not forward's static-surface variant:
// `SH_BACKFACE_NONE` (a moving skinned entity is not a static world
// surface) with Chebyshev probe-occlusion on. Baked static direct is computed
// here via `sample_sh_baked`; group 2 carries the live dynamic-direct loop
// (`accumulate_dynamic_direct`) plus the shadow-receipt bindings (b5–b8): the
// per-fragment runtime records are evaluated with spot/point shadow attenuation
// and summed into the SH composition: dynamic-tier records first, then the raw
// AnimatedBakedLights tail, then selected-static records.
//
// Design note: skinned_depth.wgsl carries a matching `skin_matrix` helper for
// its position-only path. WGSL has no shared module include, so keep changes to
// skinning math mirrored across both shaders.

// --- Group 0: camera ---------------------------------------------------------
// Reuses the renderer's camera uniform (the full forward `Uniforms` buffer, at
// forward's offsets). The mesh reads `view_proj`, the eye and the specular
// style bit of `spec_shadowmask_flags`; the viewmodel's buffer is the main
// frame's bytes with only `view_proj` replaced, and the planar mirror's
// carries the mirror's eye.
struct CameraUniforms {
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
    direct_scale: f32,
    has_scatter: u32,
    has_direct: u32,
    total_light_count: u32,
    spec_shadowmask_flags: u32,
};
@group(0) @binding(0) var<uniform> camera: CameraUniforms;

// --- Group 1: material -------------------------------------------------------
// The layout `build_material_bind_group` produces. Every slot reads through
// the model's sampler at the mesh UV; `skinned_mesh_material.wgsl` reads them.
// The uniform is the world `MaterialUniform`'s 32 bytes; a model reads its
// shininess (the exponent without `_p`) and glow strength, never Surface Depth.
struct SkinnedMaterialUniform {
    shininess: f32,
    emissive_strength: f32,
    _surface_depth_band: vec2<f32>,
    _surface_depth: vec4<f32>,
};
@group(1) @binding(0) var base_texture: texture_2d<f32>;
@group(1) @binding(1) var emissive_texture: texture_2d<f32>;
@group(1) @binding(2) var spec_texture: texture_2d<f32>;
@group(1) @binding(3) var<uniform> material: SkinnedMaterialUniform;
@group(1) @binding(4) var normal_texture: texture_2d<f32>;
// Named for `material_shading.wgsl`'s slot; a model binds its character-model
// sampler here: nearest magnification, linear minification + mips, no
// anisotropy.
@group(1) @binding(5) var aniso_sampler: sampler;

// `material_shading.wgsl`'s read hook. A model reads every slot at the mesh UV
// through its own sampler: no texel-grid warp.
fn sample_post_retro(tex: texture_2d<f32>, samp: sampler, uv: vec2<f32>,
                     ddx: vec2<f32>, ddy: vec2<f32>) -> vec4<f32> {
    return textureSampleGrad(tex, samp, uv, ddx, ddy);
}

// --- Group 2: runtime direct lighting ----------------------------------------
// Filled by the runtime-light upload. Binding map PINNED across both M10 mesh specs (the BGL
// in render/mesh_pass.rs is authoritative): b0 runtime light records (dynamic
// tier first, raw AnimatedBakedLights tail second, selected-static records
// last), b1 matching per-light influence
// volumes, b2 scripted-animation descriptors (forward's group-3 b13
// `scripted_light_descriptors`, SAME buffer), b3 scripted-animation curve samples
// (forward's group-3 b12 `anim_samples`, SAME buffer), b4 the mesh-side params
// uniform. b5–b8 carry the shadow-receipt bindings (declared further below).
//
// All of b0–b8 are DECLARED and READ: the per-fragment dynamic-light loop
// (`accumulate_dynamic_direct`) consumes them. The appended shared helpers also
// resolve their module-scope names against these declarations —
// `curve_eval.wgsl` reads `anim_samples` (b3) and `light_eval.wgsl` reads the
// `AnimationDescriptor` type (declared below). `GpuLight` / `AnimationDescriptor`
// mirror forward.wgsl's same-named structs (the underlying buffers are the same).
struct GpuLight {
    position_and_type: vec4<f32>,
    color_and_falloff_model: vec4<f32>,
    direction_and_range: vec4<f32>,
    cone_angles_and_pad: vec4<f32>,
};
@group(2) @binding(0) var<storage, read> lights: array<GpuLight>;
// Per-light influence volume: xyz = sphere center, w = radius.
@group(2) @binding(1) var<storage, read> light_influence: array<vec4<f32>>;

// Per-light scripted-animation descriptor — mirrors forward.wgsl's
// `AnimationDescriptor` (48 B; see render/sh_volume.rs ANIMATION_DESCRIPTOR_SIZE).
// Consumed by the appended `light_eval.wgsl` helpers (e.g.
// `light_eval_animated_direction`) from the dynamic-light loop.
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
@group(2) @binding(2) var<storage, read> scripted_light_descriptors: array<AnimationDescriptor>;
// Scripted-animation curve samples (packed f32). `curve_eval.wgsl` (appended to
// this source) reads `anim_samples` by lexical name; this declaration satisfies
// that reference. Same buffer forward binds at its group-3 b12.
@group(2) @binding(3) var<storage, read> anim_samples: array<f32>;

// Mesh-side group-2 params uniform: total runtime-direct record count (dynamic
// tier, raw AnimatedBakedLights tail, then selected-static records), the frame's render-clock
// `time` (the SAME value the renderer writes to forward `Uniforms.time` that
// frame, so the scripted curves stay phase-coherent), and `light_term_mask` —
// the renderer's per-frame mask snapshot, matching forward's group-0 mask that
// frame. `ambient_floor` is the SAME constant ambient
// fill the renderer uploads to forward `Uniforms.ambient_floor` that frame; added
// once in `fs_main` so shadowed mesh faces lift with the diagnostics slider.
// Mirrors `MeshLightParams` in render/mesh_pass.rs. The count boundaries are:
// `[0, dynamic_light_count)` dynamic tier;
// `[dynamic_light_count, scripted_light_count)` raw AnimatedBakedLights tail;
// `[scripted_light_count, light_count)` selected-static records. The latter two
// regions address metadata tails; only the selected-static suffix lacks descriptors.
struct MeshLightParams {
    light_count: u32,
    time: f32,
    light_term_mask: u32,
    ambient_floor: f32,
    dynamic_light_count: u32,
    // Exclusive end of the descriptor-backed prefix: dynamic tier plus raw
    // AnimatedBakedLights tail. The selected-static suffix follows and lacks descriptors.
    scripted_light_count: u32,
    indirect_scale: f32,
    _pad2: u32,
};
@group(2) @binding(4) var<uniform> mesh_light_params: MeshLightParams;
const SHADOWMASK_META_VEC4S_PER_RECORD: u32 = 2u;

// --- Group 2 (cont.): shadow receipt (M10 mesh shadow receipt Task 2) ---------
// b5–b8 alias the SAME pool-owned GPU resources the forward pass binds in its
// group 5, via a MESH-SPECIFIC layout (the BGL in render/mesh_pass.rs is
// authoritative; it omits forward's SDF-factor + scene-depth entries the mesh
// must not sample). The appended `shadow_sample.wgsl` references these four
// names (`spot_shadow_depth`, `spot_shadow_compare`, `light_space_matrices`,
// `point_shadow_cube`) by lexical resolution — the SAME binding-agnostic
// composition forward.wgsl uses. DECLARED here and SAMPLED by
// `accumulate_dynamic_direct`: its per-light visibility term calls
// `sample_spot_shadow` (spot slot `cone_angles_and_pad.z`) and
// `sample_point_shadow` (cube slot `cone_angles_and_pad.w`).
//
// b7 is a UNIFORM (`array<mat4x4<f32>, 96>` = MAX_SPOT_SHADOW_SLOTS) — NOT storage —
// to keep the fragment storage-buffer count at 4 (rendering_pipeline.md §10);
// it stays well under the 16 KiB uniform cap. Matches forward's group-5 b2.
@group(2) @binding(5) var spot_shadow_depth: texture_depth_2d_array;
@group(2) @binding(6) var spot_shadow_compare: sampler_comparison;
struct LightSpaceMatrices {
    m: array<mat4x4<f32>, 96>,
};
@group(2) @binding(7) var<uniform> light_space_matrices: LightSpaceMatrices;
// The inline tag on the declaration below marks it for the no-cube shader
// variant: on an adapter without `CUBE_ARRAY_TEXTURES`,
// `render::strip_point_shadow_cube` strips the tagged declaration (and
// neutralizes `sample_point_shadow`), so the shader matches a group-2 BGL that
// omits b8. Mirrors forward.wgsl's group-5 b5 cube binding — tag placed inline
// on the declaration line, NOT in this prose, so the strip drops the right line.
@group(2) @binding(8) var point_shadow_cube: texture_depth_cube_array; // CUBE_SHADOW_BINDING
@group(2) @binding(9) var promoted_spot_depth_cache: texture_depth_2d_array;
@group(2) @binding(10) var promoted_cube_depth_cache: texture_depth_cube_array; // CUBE_SHADOW_BINDING


// --- Group 3: skinned instance data ------------------------------------------
// `bone_palette` is the SHARED palette storage buffer; every instance's run of
// `BonePaletteEntry` (one mat4 per joint) is appended into it. Each instance's
// `Instance.base_index` selects its run; `Instance.model` is its per-instance
// world transform (the entity transform; basis/scale conversion folded in
// Rust-side — see render/mesh_pass.rs — which for glTF Y-up/RH/meters → engine
// Y-up/RH/meters is the identity).
struct BonePaletteEntry {
    matrix: mat4x4<f32>,
};
@group(3) @binding(0) var<storage, read> bone_palette: array<BonePaletteEntry>;

// Per-instance data, one entry per batched instance, read by
// `@builtin(instance_index)`. std430 layout: `model` (mat4x4, 64 B) then a
// trailing `vec4<u32>` whose x is the palette base index and whose y is the
// `shadowBiasScale` f32 bitcast, with the dissolve bit and the declared glow in
// zw — total 80 B, base at byte 64 and bias scale at byte 68. The base index
// NEVER travels through `first_instance` (DX12 reads it as 0,
// gfx-rs/wgpu#2471); it lives here, addressed by the instance index. This SSBO
// is shaped to drop into `multi_draw_indexed_indirect` later without a contract
// change; this pass draws with instanced `draw_indexed`.
struct Instance {
    model: mat4x4<f32>,
    // x = base index into `bone_palette`; y = bitcast<f32>(shadowBiasScale).
    // z bit 0 = the near-camera dissolve skips the instance (the first-person
    // viewmodel). The rest of z and all of w = the instance's declared glow,
    // 0 where it declares none (`skinned_mesh_material.wgsl`).
    base_and_pad: vec4<u32>,
};
@group(3) @binding(1) var<storage, read> instances: array<Instance>;

// --- Group 4: SH volume superset (baked indirect + baked static direct) ------
// Binds `mesh_bind_group` / `mesh_bind_group_layout` — the SUPERSET of the
// shared SH bind group. It adds direct atlas at binding 15 and the mesh-only
// `DynamicDirectParams` uniform at binding 16 on top of the shared entries
// (b1/b2/b10/b11/b12/b13/b14). Group 3 is locked to instance data; group 2
// carries the live dynamic-direct loop + shadow-receipt bindings (b0–b8).
// The appended `sh_sample.wgsl` helper reads the shared bindings by lexical
// name. The animated-layer storage buffers (b11/b12/b13) live in the layout
// but are not declared here — the mesh path never evaluates animated layers
// (mirrors billboard.wgsl); omitting undeclared bindings is legal in WGSL.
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

@group(4) @binding(1) var sh_total_atlas: texture_2d_array<f32>;
@group(4) @binding(2) var sh_atlas_sampler: sampler;
@group(4) @binding(10) var<uniform> sh_grid: ShGridInfo;
@group(4) @binding(14) var sh_depth_moments: texture_3d<u32>;
// Per-direction depth tiles (id 59); a tiled probe's moment G names its tile.
@group(4) @binding(18) var sh_depth_tiles: texture_2d<f32>;
// The promotion handoff direct SH atlas: baked direct with promoted lights
// subtracted, which the shadowed runtime loop adds back. Bound at
// `BIND_SH_DIRECT_ATLAS` (group 4 binding 15) on the mesh group-4 superset by
// render/sh_volume.rs. Same octahedral tile geometry as `sh_total_atlas`, so it
// samples through the shared `sh_sample.wgsl` chain with the same grid/sampler.
@group(4) @binding(15) var sh_direct_atlas: texture_2d_array<f32>;

// Mesh-only dynamic-direct params (binding 16). Direct scale and `has_direct`
// reach the mesh through this dedicated uniform; of group 0 the mesh reads
// only the camera fields and the specular style. std140: padded to 16 bytes.
//   scale      — multiplies the baked direct term (0..1).
//   has_direct — 0 when the baked DIRECT SH section is absent; the direct term
//                is forced to 0 (fall back to indirect-only) with no error.
struct DynamicDirectParams {
    scale: f32,
    _pad0: u32,
    has_direct: u32,
    _pad1: u32,
};
@group(4) @binding(16) var<uniform> dynamic_direct: DynamicDirectParams;

struct VertexInput {
    @location(0) position: vec3<f32>,
    // base_uv is stored u16-quantized; the vertex layout declares it Unorm16x2
    // (render/mesh_pass.rs), so it arrives here hardware-decoded to 0..1 floats.
    @location(1) base_uv: vec2<f32>,
    @location(2) normal_oct: vec2<u32>,
    @location(3) tangent_packed: vec2<u32>,
    // u8x4 joints + u8x4 weights, both supplied as Uint32x... no — see
    // render/mesh_pass.rs vertex layout: joints arrive as Uint8x4 (→ vec4<u32>)
    // and weights as Unorm8x4 (→ vec4<f32> already normalized 0..1).
    @location(4) joints: vec4<u32>,
    @location(5) weights: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) world_normal: vec3<f32>,
    // Skinned world-space position (`model * skin * bind_pos`), used by the
    // fragment to key the SH irradiance lookup. The clip position above is this
    // same point projected; the SH sampler needs the un-projected world point.
    @location(2) world_position: vec3<f32>,
    // Flat per-instance authoring scalar read from Instance.base_and_pad.y.
    @location(3) @interpolate(flat) shadow_bias_scale: f32,
    // Skinned tangent and bitangent sign, decoded as forward decodes them,
    // for the normal map's TBN.
    @location(4) world_tangent: vec3<f32>,
    @location(5) bitangent_sign: f32,
    // Depth along the view axis, metres, for the near-camera dissolve; far
    // past its band where the instance skips it.
    @location(6) dissolve_depth: f32,
    // The instance's packed glow, Instance.base_and_pad.zw as uploaded; the
    // fragment decodes it (`skinned_mesh_material.wgsl`).
    @location(7) @interpolate(flat) glow: vec2<u32>,
};

// A `dissolve_depth` that always draws whole.
const DISSOLVE_DEPTH_SKIPPED: f32 = 1000.0;
// The bit of Instance.base_and_pad.z that asks for it; the glow's colour takes
// the rest of the lane.
const DISSOLVE_SKIPPED_BIT: u32 = 1u;

// Octahedral unit-vector decode — copied verbatim from forward.wgsl so the
// skinned stream decodes normals with identical math. This is a deliberate
// deviation from rendering_pipeline.md §8's shared-helper append pattern:
// WGSL's string-append composition doesn't support the binding-agnostic
// helper shape for a pure math function like this. As a consequence, this
// copy MUST be updated in lock-step if `forward.wgsl::oct_decode` ever changes.
fn oct_decode(enc: vec2<u32>) -> vec3<f32> {
    let ox = f32(enc.x) / 65535.0 * 2.0 - 1.0;
    let oy = f32(enc.y) / 65535.0 * 2.0 - 1.0;
    let z = 1.0 - abs(ox) - abs(oy);
    var x: f32;
    var y: f32;
    if z < 0.0 {
        x = (1.0 - abs(oy)) * select(-1.0, 1.0, ox >= 0.0);
        y = (1.0 - abs(ox)) * select(-1.0, 1.0, oy >= 0.0);
    } else {
        x = ox;
        y = oy;
    }
    return normalize(vec3<f32>(x, y, z));
}

// Blend the four joint matrices for this vertex into one skinning matrix.
// Weights arrive already normalized (Unorm8x4 → 0..1); they are expected to sum
// to ~1. A rigid (no-skin) vertex is joint 0 weight 1 (the degenerate case),
// which yields exactly `bone_palette[base].matrix`.
fn skin_matrix(joints: vec4<u32>, weights: vec4<f32>, base: u32) -> mat4x4<f32> {
    let m0 = bone_palette[base + joints.x].matrix;
    let m1 = bone_palette[base + joints.y].matrix;
    let m2 = bone_palette[base + joints.z].matrix;
    let m3 = bone_palette[base + joints.w].matrix;
    return m0 * weights.x + m1 * weights.y + m2 * weights.z + m3 * weights.w;
}

@vertex
fn vs_main(in: VertexInput, @builtin(instance_index) instance_index: u32) -> VertexOutput {
    var out: VertexOutput;

    let instance = instances[instance_index];
    let base = instance.base_and_pad.x;
    out.shadow_bias_scale = bitcast<f32>(instance.base_and_pad.y);
    let skin = skin_matrix(in.joints, in.weights, base);

    // Skin → model → view-proj. Skinning acts in model space; the model matrix
    // places the instance in the world (and folds any basis conversion); the
    // camera view-proj projects to clip space.
    let skinned_pos = skin * vec4<f32>(in.position, 1.0);
    let world_pos = instance.model * skinned_pos;
    out.clip_position = camera.view_proj * world_pos;
    out.world_position = world_pos.xyz;
    // A perspective clip w is the view depth.
    out.dissolve_depth = select(
        out.clip_position.w,
        DISSOLVE_DEPTH_SKIPPED,
        (instance.base_and_pad.z & DISSOLVE_SKIPPED_BIT) != 0u,
    );
    out.glow = instance.base_and_pad.zw;

    out.uv = in.base_uv;

    // Decoded bind-pose normal, transformed by the skin + model upper-3x3. The
    // fragment's geometric normal, and its shading normal where the material
    // has no normal map.
    let n_bind = oct_decode(in.normal_oct);
    let skin3 = mat3x3<f32>(skin[0].xyz, skin[1].xyz, skin[2].xyz);
    let model3 = mat3x3<f32>(instance.model[0].xyz, instance.model[1].xyz, instance.model[2].xyz);
    // Upper-3×3 is correct only for rotation and uniform scale. Per-instance
    // non-uniform scale requires the inverse-transpose of model3 here instead;
    // the broadening lighting task must make that switch if it introduces
    // non-uniform scale on skinned instances.
    out.world_normal = normalize(model3 * (skin3 * n_bind));
    // Tangent: forward's decode (15-bit v, sign in the top bit), then the same
    // skin + model upper-3×3. The fragment re-orthogonalizes it. A reflecting
    // transform (negative determinant) reverses cross(N, T) against the
    // transformed bitangent, so it flips the sign to keep relief the right way.
    let sign_bit = in.tangent_packed.y & 0x8000u;
    let v_16bit = (in.tangent_packed.y & 0x7FFFu) * 65535u / 32767u;
    let t_bind = oct_decode(vec2<u32>(in.tangent_packed.x, v_16bit));
    out.world_tangent = model3 * (skin3 * t_bind);
    let reflects = determinant(model3) * determinant(skin3) < 0.0;
    out.bitangent_sign = select(-1.0, 1.0, sign_bit != 0u) * select(1.0, -1.0, reflects);

    return out;
}

// The depth-aware octahedral irradiance sampler lives in `sh_sample.wgsl`,
// concatenated after this source at pipeline-build time (render/mesh_pass.rs).
// It reads `sh_total_atlas`, `sh_atlas_sampler`, `sh_grid`, and
// `sh_depth_moments` (declared at group 4 above) by lexical name. The helper
// derives invalid (in-wall) probes from the depth-moment word, applies moment
// visibility, and renormalizes survivors.

// Baked indirect (`.a`) and, with `want_direct`, baked static direct (`.b`)
// from ONE probe walk: one lookup setup, one set of corner weights, both
// atlases. Without it only the indirect atlas is read and `.b` is 0.
//
// Backface rejection is OFF (entities are not static surfaces — the billboard
// precedent). The lookup is biased toward the lit side by a fraction of a cell
// along the shading normal and clamped to the grid, then the shared helper
// blends the 8 corners with Chebyshev probe-occlusion gated by
// `sh_grid.probe_occlusion`.
fn sample_sh_baked(
    world_pos: vec3<f32>,
    shading_normal: vec3<f32>,
    geo_normal: vec3<f32>,
    want_direct: bool,
) -> ShDirPair {
    if sh_grid.has_sh_volume == 0u {
        return ShDirPair(vec3<f32>(0.0), vec3<f32>(0.0));
    }

    const SH_NORMAL_OFFSET_M: f32 = 0.1;
    let offset_world = world_pos + shading_normal * SH_NORMAL_OFFSET_M * sh_grid.cell_size;
    let gdims_u = sh_grid.grid_dimensions;
    let gdims_f = max(vec3<f32>(gdims_u) - vec3<f32>(1.0), vec3<f32>(0.0));
    let cell_coord = (offset_world - sh_grid.grid_origin) /
        max(sh_grid.cell_size, vec3<f32>(1.0e-6));
    let gf = clamp(cell_coord, vec3<f32>(0.0), gdims_f);
    let gi = vec3<u32>(floor(gf));
    let gfrac = fract(gf);
    let probe_occlusion = sh_grid.probe_occlusion != 0u;

    if want_direct {
        return sample_sh_indirect_direct_corners(
            sh_direct_atlas, gi, gfrac, offset_world, shading_normal, geo_normal,
            SH_BACKFACE_NONE, probe_occlusion,
        );
    }
    return ShDirPair(
        sample_sh_indirect_corners_depth_aware(
            gi, gfrac, offset_world, shading_normal, geo_normal, SH_BACKFACE_NONE, probe_occlusion,
        ),
        vec3<f32>(0.0),
    );
}

// Runtime direct light loop — consumes the dynamic prefix, raw animated-baked
// tail, and selected-static suffix for entity receivers: Lambert against the
// material's shading normal, and selected-static specular only (the dynamic
// prefix and animated tail stay diffuse-only). Each per-light term is attenuated by
// the light's shadow map: the spot slot from `cone_angles_and_pad.z` indexes
// `light_space_matrices` for `sample_spot_shadow`, the cube slot from
// `cone_angles_and_pad.w` drives `sample_point_shadow` — sentinel 0xFFFFFFFF on
// either ⇒ unshadowed (×1.0). Slot logic is identical to forward.wgsl's dynamic
// loop; the shadow factor folds into the per-light attenuation.
//
// `use_dynamic` is the dynamic-direct bit gate computed in `fs_main` from the
// frame's light-term mask. When the bit is clear, the loop bound is forced to 0
// — the SAME `select(0u, light_count, use_dynamic)` clamp forward applies — so the term
// contributes nothing. With `light_count == 0` (or the gate off) the loop returns
// zero and the composition reduces to indirect + baked direct; the accumulator
// starts at zero, so a zero-trip loop adds nothing.
//
// `n` is the GEOMETRIC normal (shadow receiver offset); diffuse and specular
// read the material's shading normal `m.n`. Specular follows the mover rule:
// only selected-static records (`i >= scripted_light_count`), behind mask bit
// 0x40, at the material's point (`skinned_light_specular`). Such a record is
// skipped only when neither the fragment nor that point is in its influence.
fn accumulate_dynamic_direct(
    world_pos: vec3<f32>,
    n: vec3<f32>,
    bias_factor: f32,
    use_dynamic: bool,
    use_specular: bool,
    m: SkinnedMaterial,
) -> SkinnedDirect {
    var total = vec3<f32>(0.0);
    var specular = vec3<f32>(0.0);
    let light_count = select(0u, mesh_light_params.light_count, use_dynamic);
    for (var i: u32 = 0u; i < light_count; i = i + 1u) {
        let texel_specular = use_specular
            && i >= mesh_light_params.scripted_light_count
            && m.spec.intensity > 0.0;
        var cache_layer = -1i;
        // Baked promoted records begin after the dynamic prefix. The raw
        // section-45 tail keeps descriptors through `scripted_light_count`,
        // but uses this preceding metadata prefix for its static world-depth
        // cache layer; selected-static records follow it.
        if i >= mesh_light_params.dynamic_light_count {
            let promoted_index = i - mesh_light_params.dynamic_light_count;
            let meta_index = mesh_light_params.light_count
                + promoted_index * SHADOWMASK_META_VEC4S_PER_RECORD;
            if meta_index + 1u < arrayLength(&light_influence) {
                cache_layer = i32(light_influence[meta_index + 1u].w);
            }
        }
        // Influence-volume early-out: pure optimization — no pixel change.
        let influence = light_influence[i];
        let inf_radius = influence.w;
        var pixel_reached = true;
        if inf_radius <= 1.0e30 {
            let d = world_pos - influence.xyz;
            pixel_reached = !(dot(d, d) > inf_radius * inf_radius);
            let p = m.spec_point.position - influence.xyz;
            let point_reached = texel_specular && !(dot(p, p) > inf_radius * inf_radius);
            if !pixel_reached && !point_reached {
                continue;
            }
        }

        let light = lights[i];
        let light_type = bitcast<u32>(light.position_and_type.w);
        let falloff_model = bitcast<u32>(light.color_and_falloff_model.w);

        var effective_color = light.color_and_falloff_model.xyz;
        var effective_aim = light.direction_and_range.xyz;
        // The descriptor buffer covers the dynamic tier and section-45's raw
        // animated-baked tail. Selected-static records append after it and
        // retain their packed GpuLight values.
        if i < mesh_light_params.scripted_light_count {
            let scripted_desc = scripted_light_descriptors[i];
            if scripted_desc.is_active != 0u {
                let cycle_t = animation_curve_t(
                    scripted_desc.period,
                    scripted_desc.phase,
                    mesh_light_params.time,
                );
                // Catmull-Rom overshoot can dip below zero; clamp so an animated
                // light never emits negative, sign-flipped light.
                if scripted_desc.color_count > 0u {
                    let unit_sample = max(
                        sample_color_catmull_rom(
                            scripted_desc.color_offset,
                            scripted_desc.color_count,
                            cycle_t,
                            scripted_desc.base_color,
                        ),
                        vec3<f32>(0.0),
                    );
                    let intensity = light_eval_scripted_intensity_scalar(
                        light.color_and_falloff_model.xyz,
                        scripted_desc.base_color,
                    );
                    let brightness = max(
                        sample_curve_catmull_rom(
                            scripted_desc.brightness_offset,
                            scripted_desc.brightness_count,
                            cycle_t,
                        ),
                        0.0,
                    );
                    effective_color = unit_sample * intensity * brightness;
                } else if scripted_desc.brightness_count > 0u {
                    let brightness = max(
                        sample_curve_catmull_rom(
                            scripted_desc.brightness_offset,
                            scripted_desc.brightness_count,
                            cycle_t,
                        ),
                        0.0,
                    );
                    effective_color = light.color_and_falloff_model.xyz * brightness;
                }
                if light_type == 1u && scripted_desc.direction_count > 0u {
                    effective_aim = light_eval_animated_direction(scripted_desc, cycle_t, effective_aim);
                }
            } else if light_eval_scripted_descriptor_present(scripted_desc) {
                effective_color = vec3<f32>(0.0);
            }
        }

        var L: vec3<f32>;
        var attenuation: f32;
        // This fragment's own pool shadow, kept apart for the specular term.
        var light_shadow = 1.0;

        switch light_type {
            case 0u: {
                let to_light = light.position_and_type.xyz - world_pos;
                let dist = length(to_light);
                L = to_light / max(dist, 0.0001);
                attenuation = light_eval_falloff(dist, light.direction_and_range.w, falloff_model);

                // Dynamic point-light cube shadow — mirrors forward.wgsl's case
                // 0u. The cube slot rides in `cone_angles_and_pad.w` (sentinel
                // 0xFFFFFFFF = no slot, i.e. the light was not ranked into the
                // cube pool). A point light without a slot keeps its unshadowed
                // attenuation. On a no-`CUBE_ARRAY_TEXTURES` adapter the stripped
                // `sample_point_shadow` returns 1.0, so this call site validates
                // and lights the mesh unshadowed. Folded into `attenuation` so the
                // dynamic point term is shadowed exactly once (no lightmap touched).
                let cube_slot = bitcast<u32>(light.cone_angles_and_pad.w);
                if cube_slot != 0xFFFFFFFFu {
                    var shadow: f32;
                    if i >= mesh_light_params.dynamic_light_count {
                        shadow = sample_point_shadow_with_static(
                            cube_slot,
                            cache_layer,
                            light.position_and_type.xyz,
                            world_pos,
                            n,
                            SKINNED_SCALE * bias_factor,
                            light.direction_and_range.w,
                        );
                    } else {
                        shadow = sample_point_shadow(
                            cube_slot, light.position_and_type.xyz, world_pos, n,
                            SKINNED_SCALE * bias_factor, light.direction_and_range.w,
                        );
                    }
                    attenuation = attenuation * shadow;
                    light_shadow = shadow;
                }
            }
            case 1u: {
                let to_light = light.position_and_type.xyz - world_pos;
                let dist = length(to_light);
                L = to_light / max(dist, 0.0001);
                let dist_falloff = light_eval_falloff(dist, light.direction_and_range.w, falloff_model);
                let cone = light_eval_cone_attenuation(
                    L,
                    effective_aim,
                    light.cone_angles_and_pad.x,
                    light.cone_angles_and_pad.y,
                );
                attenuation = dist_falloff * cone;

                // Dynamic spot shadow — mirrors forward.wgsl's case 1u. The spot
                // slot rides in `cone_angles_and_pad.z` (sentinel 0xFFFFFFFF = no
                // slot ⇒ unshadowed). A valid slot indexes `light_space_matrices`
                // and folds the PCF visibility into `attenuation`.
                let slot_index = bitcast<u32>(light.cone_angles_and_pad.z);
                if slot_index != 0xFFFFFFFFu {
                    let light_proj = light_space_matrices.m[slot_index];
                    var shadow: f32;
                    if i >= mesh_light_params.dynamic_light_count {
                        shadow = sample_spot_shadow_with_static(
                            slot_index,
                            cache_layer,
                            light.position_and_type.xyz,
                            world_pos,
                            n,
                            SKINNED_SCALE * bias_factor,
                            light_proj,
                        );
                    } else {
                        shadow = sample_spot_shadow(
                            slot_index, light.position_and_type.xyz, world_pos, n,
                            SKINNED_SCALE * bias_factor, light_proj,
                        );
                    }
                    attenuation = attenuation * shadow;
                    light_shadow = shadow;
                }
            }
            default: {
                // Directional light (case 2u and any unknown discriminant).
                L = -effective_aim;
                attenuation = 1.0;
            }
        }

        if pixel_reached {
            let NdotL = max(dot(m.n, L), 0.0);
            total = total + effective_color * attenuation * NdotL;
        }
        if texel_specular {
            specular = specular + skinned_light_specular(light, light_shadow, m);
        }
    }
    return SkinnedDirect(total, specular);
}

// Both entries dissolve after shading, so every implicit derivative is taken
// before a pixel is discarded.
fn near_dissolved(in: VertexOutput) -> bool {
    return near_dissolve_cuts(vec2<u32>(in.clip_position.xy), in.dissolve_depth);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let shaded = skinned_shade(in);
    if near_dissolved(in) {
        discard;
    }
    return shaded.colour;
}

// At a tier that runs the glossy floor layer: the colour, then the colour
// with its highlight left out (rendering_pipeline.md §7.3a, Glossy world
// faces, Floors).
struct SkinnedHighlightFreeOutput {
    @location(0) colour: vec4<f32>,
    @location(1) highlight_free: vec4<f32>,
};

@fragment
fn fs_main_highlight_free(in: VertexOutput) -> SkinnedHighlightFreeOutput {
    let shaded = skinned_shade(in);
    if near_dissolved(in) {
        discard;
    }
    return SkinnedHighlightFreeOutput(shaded.colour, shaded.highlight_free);
}

fn skinned_shade(in: VertexOutput) -> SkinnedShaded {
    // SH-lit: sample base color, multiply by baked indirect irradiance, then add
    // the baked static-direct term (group 4 binding 15; gated by `has_direct`).
    // The runtime dynamic-direct term (group 2) is summed below before the albedo
    // multiply, via `accumulate_dynamic_direct`.
    // The material's shading normal drives the octahedral direction lookup;
    // the skinned vertex normal is the (unused, backface rejection off)
    // geometric one.
    let base_color = textureSample(base_texture, aniso_sampler, in.uv);
    let n = normalize(in.world_normal);
    // Every material slot is read here, in uniform control flow and ahead of
    // the light loop.
    let m = skinned_material(
        in,
        n,
        dpdx(in.uv),
        dpdy(in.uv),
        dpdx(in.world_position),
        dpdy(in.world_position),
    );
    // Baked indirect and static direct share one probe walk: same point, same
    // normal, same weights. Without a baked DIRECT section (`has_direct == 0`)
    // only the indirect atlas is read and the direct term is 0.
    let baked = sample_sh_baked(in.world_position, m.n, n, dynamic_direct.has_direct != 0u);
    let indirect = baked.a * mesh_light_params.indirect_scale;
    let direct = dynamic_direct.scale * baked.b;
    // SH indirect and baked-direct isolation happens in their respective atlas
    // compose passes. The mesh only gates its in-shader ambient and runtime-direct
    // terms with the per-frame snapshot it receives at group 2.
    let light_terms = mesh_light_params.light_term_mask;
    let use_ambient_floor = (light_terms & 0x01u) != 0u;
    let use_dynamic = (light_terms & 0x20u) != 0u;
    let use_specular = (light_terms & 0x40u) != 0u;

    // Runtime dynamic-direct term, summed alongside the baked indirect + direct
    // terms (forward adds dynamic into the composition; it does not re-weight).
    let dynamic = accumulate_dynamic_direct(
        in.world_position,
        n,
        in.shadow_bias_scale,
        use_dynamic,
        use_specular,
        m,
    );

    var lighting = indirect + direct;
    // Add the ambient floor once as a constant additive fill — disjoint from the
    // indirect/baked-direct/dynamic terms, so it lifts shadowed faces without
    // double-counting any light. Mirrors forward.wgsl's ambient-floor term
    // (`total_light = vec3(ambient_floor) + indirect + static_direct`,
    // rendering_pipeline.md §4 composition); summed before the albedo multiply.
    if use_ambient_floor {
        lighting = vec3<f32>(mesh_light_params.ambient_floor) + lighting;
    }
    lighting = lighting + dynamic.diffuse;
    // Glow sits outside the light-term mask; the highlight inside it.
    return skinned_compose(base_color, lighting, dynamic.specular, m);
}
