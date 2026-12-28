// Main forward pass — direct lighting via a flat per-fragment light loop
// plus a scalar ambient floor, with baked octahedral-atlas irradiance indirect.
// See: context/lib/rendering_pipeline.md §4

struct Uniforms {
    view_proj: mat4x4<f32>,
    camera_position: vec3<f32>,
    ambient_floor: f32,
    light_count: u32,
    // Elapsed seconds since renderer start. Consumed by SH animated-layer
    // evaluation; wrapping is handled per-light via fract().
    time: f32,
    // `LightTermMask` from the dev-tools diagnostics checkboxes. Bits 0..=6
    // independently gate the lighting terms; bit 7 is reserved/emissive and
    // intentionally unwired.
    light_term_mask: u32,
    // Per-frame multiplier on the SH indirect term, snapshotted once per frame
    // and shared by every SH surface (world, fluid, billboard, mesh, mover).
    // 1.0 preserves baked intensity; lower values suppress SH fill to keep
    // lightmap shadow contrast.
    indirect_scale: f32,
    // Gates whether the half-res SDF visibility target is sampled at all. See
    // `SDF_SHADOW_FLAG_*` in render/mod.rs:
    //   bit 0 — an SDF atlas is loaded, so the half-res factor target holds
    //           valid per-light visibility slices. When clear (legacy PRL / no
    //           SDF atlas) the forward skips the upsample and the per-light
    //           visibility defaults to fully lit.
    // The four RGBA channels are the K = 4 per-light slices, read via
    // `slice_for_visibility`.
    sdf_shadow_flags: u32,
    // `SdfShadowMode` debug selector:
    //   0 = On        — apply SDF shadow factors normally.
    //   1 = Off       — force all per-light SDF visibility to 1.0.
    //                   Shadow-map (enemy) shadows are unaffected.
    //   2 = Visualize — replace the final shaded color with a grayscale view
    //                   of the first per-light visibility slice (R = slot 0).
    //   5 = Visualize shadowmask union subtraction magnitude.
    //   6 = Visualize raw promoted-light pool visibility (darkest wins).
    sdf_shadow_mode: u32,
    // Dev toggle (non-zero ⇒ force per-light SDF visibility to 1.0). Used by
    // the "no double-count" visual AC: with every sdf light's visibility
    // forced fully lit, the per-light diffuse sum must reproduce the
    // pre-change render with no brightening (disjoint sets guarantee the term
    // is purely additive). Set via the Diagnostics panel checkbox.
    sdf_force_visibility_one: u32,
    // --- dynamic-direct tail (baked-static-direct-sh Task 6) ---
    // These belong to the DYNAMIC (entity / billboard) path and are NOT read by
    // the forward fragment. They are declared here only to keep the shared
    // group-0 `Uniforms` byte layout in lockstep (the 4-way contract: Rust
    // writer + forward.wgsl + billboard.wgsl + wireframe.wgsl). The first
    // field repurposes the former `_sdf_pad1` slot; the rest land in a fresh
    // 16-byte row so the struct stride is exactly 128 — wgpu rejects the
    // pipeline if the CPU-side `UNIFORM_SIZE` and WGSL-derived stride drift.
    dynamic_direct_scale: f32,
    // Level-load-fixed billboard scatter mode: 0 unavailable, 1 static base,
    // 2 composed animated. Forward does not read it; the field preserves the
    // shared 128-byte ABI.
    has_scatter: u32,
    // Bit 0: baked DIRECT SH present. Bits 1..31: raw section-45
    // AnimatedBakedLights tail count for receiver-only runtime records.
    has_direct: u32,
    total_light_count: u32,
    // Static world specular's mask word (`SPEC_SHADOWMASK_FLAG_*`). Bit 0: dev
    // toggle forcing every owner's mask visibility to 1.0. Bit 1: load-fixed,
    // set only when id 42's mask pool is really bound; owners and the union
    // subtraction read no mask without it. Bit 2: smooth specular style.
    spec_shadowmask_flags: u32,
};

// Four vec4<f32> slots — see postretro/src/lighting/mod.rs for field semantics.
struct GpuLight {
    position_and_type: vec4<f32>,
    color_and_falloff_model: vec4<f32>,
    direction_and_range: vec4<f32>,
    cone_angles_and_pad: vec4<f32>,
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;

fn animated_baked_light_tail_count() -> u32 {
    return uniforms.has_direct >> 1u;
}

@group(1) @binding(0) var base_texture: texture_2d<f32>;
// Per-material emissive color. `Rgba8UnormSrgb` decodes to linear through the
// hardware texture path, like base_texture; the black placeholder is a no-op.
@group(1) @binding(1) var emissive_texture: texture_2d<f32>;
// Per-material specular slot: R8Unorm specular, the Rg8Unorm surface map (R
// specular, G stored height) when the diffuse has an `_h.png` sibling, or
// Rgba8Unorm (B smoothness, A tint) with `_p.png` or `_t.png`. 1×1 black
// R8Unorm when no sibling exists, which zeros the intensity without a branch;
// its G reads as maximum raise, so the has-depth bit is the only guard keeping
// Surface Depth off it. A narrower slot reads B = 0 and A = 1, the no-`_p` and
// no-`_t` markers. See context/lib/resource_management.md §4.1, §4.6, §4.7.
@group(1) @binding(2) var spec_texture: texture_2d<f32>;

struct MaterialUniform {
    // The prefix's Blinn-Phong exponent: what a texel shades at without
    // smoothness in the specular slot's B (resource_management.md §4.7).
    shininess: f32,
    // The texture's baked glow strength (PRL id 60) on its emissive map.
    emissive_strength: f32,
    // --- Surface Depth (bytes 8..32) ---
    // The CPU buffer was already 32 bytes while this struct was 16, so the
    // feature needs no buffer resize, no new binding, and no change to the
    // 128-byte group-0 `Uniforms` ABI. Every byte from 8 on is zero for the flat
    // material.
    //
    // Relief band (bytes 8..16): the QUANTIZED peak raise, as a fraction of the
    // relief scale in [0, 1], and the trough in [-1, 0]. Both come from the
    // band of the mip the march reads; the CPU measures every uploaded mip at
    // load. The march starts at the peak and walks only the band down to the
    // trough; an empty band marches nothing.
    surface_depth_peak_raise: f32,
    surface_depth_trough: f32,
    // Relief scale in each direction around the true surface plane (authored
    // mid-gray): black sinks this far, white rises ~this far. Units per
    // `SURFACE_DEPTH_TEXEL_MODE` (albedo texels today). There is no
    // texel-density convention for world materials — brush UV scale is authored
    // freely in TrenchBroom — so the shader converts to meters per fragment. 0
    // disables the march entirely.
    surface_depth_meters: f32,
    // Distance at which the relief has faded fully flat, in meters.
    surface_depth_fade_distance: f32,
    // Terraces PER DIRECTION for the in-shader quantization of the signed height
    // `floor(s * levels + 0.5) / levels`; 0 leaves the stored 8-bit value alone.
    surface_depth_quantize_levels: f32,
    // Packed: bits 0..7 = max DDA steps, bits 8..11 = the RESIDENT base mip the
    // DDA reads at (a parameter, never a hardcoded 0 in WGSL, because
    // streaming will move it), bit 12 = the has-depth flag the bind-group
    // builder sets from the loaded specular slot's format, bits 13..15 unused,
    // bits 16..19 = how many dynamic lights this fragment may self-shadow (the
    // player's on/off switch rides here; zero at Off), bits 20..31 unused.
    surface_depth_march: u32,
};
@group(1) @binding(3) var<uniform> material: MaterialUniform;
// Per-material tangent-space normal map. Sampled with `aniso_sampler`. The
// neutral placeholder is (127, 127, 255, 255) which decodes to ~(0, 0, 1)
// in tangent space, so surfaces with no `_n.png` sibling render identically
// to the mesh-normal path. See context/lib/resource_management.md §4.3.
@group(1) @binding(4) var t_normal: texture_2d<f32>;
// Linear + hardware-anisotropic sampler for world and mover materials. The
// Post Retro path samples through this so hardware aniso kills grazing-angle
// shimmer while in-shader texel-grid reconstruction keeps texels crisp up
// close. The BGL and world/mover material bind groups wire it from
// `Renderer::mip_count_aniso_samplers`; see `render/mod.rs`'s group-1 BGL
@group(1) @binding(5) var aniso_sampler: sampler;

@group(2) @binding(0) var<storage, read> lights: array<GpuLight>;
// Per-light influence volume: xyz = sphere center, w = radius.
@group(2) @binding(1) var<storage, read> light_influence: array<vec4<f32>>;

// Static light buffer: specular + per-light SDF diffuse for sdf-tagged lights.
// Four vec4 slots (64 B stride); see crates/lighting/src/spec_buffer.rs
// for the CPU-side layout.
struct SpecLight {
    position_and_range: vec4<f32>, // xyz = position, w = falloff_range
    color_and_pad:      vec4<f32>, // xyz = color × intensity, w = sdf flag (>0.5 ⇒ _shadow_type sdf)
    cone_dir_and_type:  vec4<f32>, // xyz = normalized aim (spot cone, or a directional light's direction; zero for points), w = light type (0 point, 1 spot, 2 directional)
    cone_cos:           vec4<f32>, // x = cos(inner), y = cos(outer), z = billboards' animated slot, w = falloff model (0 Linear, 1 InverseDistance, 2 InverseSquared); non-spot carries 1/-1 (full bright)
};
@group(2) @binding(2) var<storage, read> spec_lights: array<SpecLight>;

// The chunk bindings below are read only by the concatenated
// `sdf_light_select.wgsl`; world specular no longer walks the chunk list.
// Chunk grid metadata — uniform buffer with `has_chunk_grid` sentinel.
// 0 = no chunk list present (SDF selection then scans the full spec buffer).
struct ChunkGridInfo {
    grid_origin: vec3<f32>,
    cell_size: f32,
    dims: vec3<u32>,
    has_chunk_grid: u32,
};
@group(2) @binding(3) var<uniform> chunk_grid: ChunkGridInfo;
// Per-chunk offset table: (offset, count) pair per chunk, linearised by
// `z * dims.x * dims.y + y * dims.x + x`.
@group(2) @binding(4) var<storage, read> chunk_offsets: array<vec2<u32>>;
// Flat index list (u32 indices into spec_lights).
@group(2) @binding(5) var<storage, read> chunk_indices: array<u32>;

// Group 3 — octahedral irradiance atlas. The sampled total atlas carries
// composed indirect irradiance. Alpha is used only as L1 stored-corner
// presence; the depth-moment word is the source of probe validity. A 3D Uint
// texture (@binding(14) sh_depth_moments) carries f16 E[d] bits in R and, in
// G, E[d²] bits or a sign-flagged reference into the depth tiles (@binding(18)).
// When `grid.has_sh_volume` is 0 the bindings point at dummy textures and
// the shader skips SH sampling. See crates/renderer/src/render/sh_volume.rs.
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

// Per-light animation descriptor — matches ANIMATION_DESCRIPTOR_SIZE (48 B)
// in crates/renderer/src/render/sh_volume.rs. Field order diverges from the spec
// prose to hit exactly 48 bytes: with the spec's original order, color_count
// ends at byte 44 and trailing vec2<f32> padding (AlignOf=8) would be pushed
// to 48, making the struct 56 B and stride 64. Instead we pack four scalars
// after base_color so color_count ends at 36; `is_active` fills the 4-byte
// implicit gap at 36..40 and the direction offsets occupy 40..48 for a 48-byte
// stride. The trailing two u32s carry the direction-channel offset + count;
// `direction_count == 0` means the spot light keeps its static `cone_direction`.
// `is_active` is toggled at runtime by the scripting layer — inactive lights
// contribute nothing to either the SH volume or the compose pass. Named
// `is_active` rather than `active` because WGSL reserves the latter as a keyword.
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

@group(3) @binding(1) var sh_total_atlas: texture_2d_array<f32>;
@group(3) @binding(2) var sh_atlas_sampler: sampler;
@group(3) @binding(10) var<uniform> sh_grid: ShGridInfo;

// Animation buffers. Always bound; anim_descriptors and anim_samples are
// consumed by the animated lightmap compose pass (group 4 binding 3) and
// also exposed here so the bind group layout is stable across passes.
@group(3) @binding(11) var<storage, read> anim_descriptors: array<AnimationDescriptor>;
@group(3) @binding(12) var<storage, read> anim_samples: array<f32>;

// One AnimationDescriptor per dynamic-direct light, indexed by the forward
// light-loop counter `i`. `is_active == 0` → static GpuLight.color used unchanged.
// Uploaded by `LightBridge::update → Renderer::upload_bridge_descriptors`.
@group(3) @binding(13) var<storage, read> scripted_light_descriptors: array<AnimationDescriptor>;
@group(3) @binding(14) var sh_depth_moments: texture_3d<u32>;
// Per-direction depth tiles (id 59); a tiled probe's moment G names its tile.
@group(3) @binding(18) var sh_depth_tiles: texture_2d<f32>;

// Group 4 — baked directional lightmap (static direct lighting). Bindings 0
// and 1 are the lightmap pool and binding 6 the mask pool, each holding a block's
// texels at the layers and offsets its group-6 table entry names (or the 1×1
// placeholders where a level has none). Irradiance layers are 2048², direction
// layers (2048 / direction texel scale)², and mask layers 2048², one placement
// per present plane. See context/lib/rendering_pipeline.md §4.
@group(4) @binding(0) var lightmap_irradiance: texture_2d_array<f32>;
@group(4) @binding(1) var lightmap_direction: texture_2d_array<f32>;
// Non-filtering (Nearest) sampler — used only for the octahedral direction
// texture (binding 1): linear interpolation of octahedral unit vectors does
// not commute with slerp.
@group(4) @binding(2) var lightmap_sampler: sampler;
// Animated-light contribution atlas (Rgba16Float). Composed each frame by
// the compute pre-pass in `animated_lightmap.rs` from per-animated-light
// baked weight maps + runtime descriptor curves. `.rgb` carries pre-shaded
// irradiance. Array slices are compact pages, not static layers: the
// binding-7 block table places each animated face's block on its page.
@group(4) @binding(3) var animated_lm_atlas: texture_2d_array<f32>;
// Filtering (Linear) sampler — used for the irradiance + animated atlases so
// baked penumbra ramps read as continuous gradients under magnification.
// `Rgba16Float` linear-filterability is a hard runtime requirement, checked at
// init (see context/lib/rendering_pipeline.md §4).
@group(4) @binding(4) var lightmap_filtering_sampler: sampler;
// Animated dominant-direction atlas (Rgba8Unorm, octahedral in .rg — decoded by
// `decode_lightmap_direction`, shared with the static direction atlas — and a
// coverage flag in .a). Composed each frame alongside the animated irradiance
// atlas. Read through the nearest sampler at binding 2 — like the static
// direction atlas, oct directions must not be linearly interpolated.
@group(4) @binding(5) var animated_lm_direction: texture_2d_array<f32>;
@group(4) @binding(6) var shadowmask_atlas: texture_2d_array<f32>;

// Animated block table. Header: reserved zero, page size, block count. Each
// block is two u32s — a packed (i16 dx, i16 dy) compact − block-local texel
// offset, then its page — two blocks per vec4 because uniform arrays stride
// 16 bytes. The array length is ANIMATED_BLOCK_CAP / 2 from `level-format`
// (`animated_lightmap_atlas.rs`), the cap the compiler enforces.
struct AnimatedBlockTable {
    _reserved: u32,
    page_size: u32,
    block_count: u32,
    _pad: u32,
    blocks: array<vec4<u32>, 4095>,
};
@group(4) @binding(7) var<uniform> animated_block_table: AnimatedBlockTable;

// Glow table. Entries below `AREA_GLOW_FIRST_ENTRY` are emissive volumes (PRL
// id 60): one rgb glow factor each, `(min + brightness × (max − min)) ×
// colour`, packed on CPU each frame a value changes. Entry 0 is "no volume",
// (1, 1, 1); entry `i + 1` is volume `i`, so the per-vertex id indexes it
// directly; read only for faces whose texture glows. Entries from
// `AREA_GLOW_FIRST_ENTRY` are area-light faces (PRL id 62), written once at
// install and read by `area_glow_factor`. The array length is
// `GLOW_TABLE_ENTRIES` from `level-format` (the 64 KiB uniform limit).
struct EmissiveVolumeTable {
    entries: array<vec4<f32>, 4096>,
};
@group(4) @binding(8) var<uniform> emissive_volume_table: EmissiveVolumeTable;

// `AREA_GLOW_FIRST_ENTRY` (level-format `area_glow`): MAX_EMISSIVE_VOLUMES + 1.
const AREA_GLOW_FIRST_ENTRY: u32 = 257u;
// The emissive ceiling (level-format `EMISSIVE_VALUE_CEILING`).
const AREA_GLOW_CEILING: f32 = 64.0;

// An area-light face's rgb glow factor, mirrored on the CPU by render-cpu
// `emissive_volume::area_glow_factor`. Three entry forms:
// - Static (w < 0): `_glow × _color`, drawn as is; `_color` is at most 1, so
//   each channel is at most the ceiling.
// - Slotted (w = slot ≥ 0, y > 0): `(_glow, 1 / intensity, 0, slot)`. The
//   descriptor's base colour carries colour × intensity, which y divides
//   back out (research.md O2).
// - Slotted at `light 0` (w = slot ≥ 0, y = 0): `(_glow, 0, packed _color,
//   slot)`. The descriptor's base colour is 0, so the colour rides z, 8 bits
//   per channel, red lowest; a colour curve replaces it, as on a lit light.
// A slotted entry reads the light's compose descriptor and the frame's
// time, as compose does, so glow and room light take one curve value per
// frame (O13). Inactive reads 0. The live `_glow × brightness` stops at the
// emissive ceiling, and so does each channel.
fn area_glow_factor(entry: vec4<f32>) -> vec3<f32> {
    if entry.w < 0.0 {
        return entry.rgb;
    }
    let slot = u32(entry.w);
    if slot >= arrayLength(&anim_descriptors) {
        return vec3<f32>(0.0);
    }
    let desc = anim_descriptors[slot];
    if desc.is_active == 0u {
        return vec3<f32>(0.0);
    }
    let t = animation_curve_t(desc.period, desc.phase, uniforms.time);
    let brightness = max(
        sample_curve_catmull_rom(desc.brightness_offset, desc.brightness_count, t),
        0.0,
    );
    var base = desc.base_color;
    var unit = entry.y;
    if entry.y <= 0.0 {
        unit = 1.0;
        base = vec3<f32>(1.0);
        if desc.color_count == 0u {
            let packed = u32(entry.z);
            base = vec3<f32>(
                f32(packed & 0xffu),
                f32((packed >> 8u) & 0xffu),
                f32((packed >> 16u) & 0xffu),
            ) / 255.0;
        }
    }
    var color = base;
    if desc.color_count > 0u {
        color = max(
            sample_color_catmull_rom(desc.color_offset, desc.color_count, t, vec3<f32>(1.0)),
            vec3<f32>(0.0),
        ) * base;
    }
    let scale = min(entry.x * brightness, AREA_GLOW_CEILING) * unit;
    return min(color * scale, vec3<f32>(AREA_GLOW_CEILING));
}

// The lightmap helpers — the vertex-stage `resolve_lightmap_block`, and
// `sample_lightmap_irradiance`, `sample_lightmap_direction`,
// `sample_lightmap_animated`, `animated_block_uv` (with its `AnimatedBlockUv`
// result) and `sample_shadowmask_atlas` — live in `lightmap_sample.wgsl`,
// concatenated after this source at pipeline-build time
// (render/pipeline_layout.rs `SHADER_SOURCE`). The snippet declares no
// bindings: it reads the group-4 bindings, `animated_block_table` and the
// group-6 `lightmap_block_table` declared here by lexical name.

// Group 5 — dynamic spot light shadow maps.
// See context/lib/rendering_pipeline.md §4.
@group(5) @binding(0) var spot_shadow_depth: texture_depth_2d_array;
@group(5) @binding(1) var spot_shadow_compare: sampler_comparison;
// Uniform (not storage) so we stay under `max_storage_buffers_per_shader_stage`
// (default limit 8 on some adapters — wgpu refuses the pipeline if we add
// a 9th). The array length MUST match `MAX_SPOT_SHADOW_SLOTS` in
// `lighting/spot_shadow.rs` (pinned by `light_space_matrices_array_len_matches_slot_limit`);
// 96 × mat4x4<f32> is 6144 bytes, well under the 16 KiB uniform cap.
struct LightSpaceMatrices {
    m: array<mat4x4<f32>, 96>,
};
@group(5) @binding(2) var<uniform> light_space_matrices: LightSpaceMatrices;
// SDF static-occluder shadow factor: half-res Rgba8Unorm. The four channels are
// the K = 4 per-light SDF visibility slices (K-selection slots 0..3):
//   R = slot 0   G = slot 1   B = slot 2   A = slot 3.
// Bilaterally upsampled per-channel inside this shader. Read via
// `textureLoad` — non-filterable on most adapters, and the bilateral filter
// re-derives its own weights so a hardware sampler buys nothing.
@group(5) @binding(3) var sdf_shadow_factor: texture_2d<f32>;
// Full-res scene depth (Depth32Float). Sampled via `textureLoad` to drive
// the depth-aware weight of each 2×2 bilateral tap so the upsample
// preserves the hard shadow edges that match the depth discontinuities of
// the geometry. The forward render pass binds the depth attachment as
// read-only (`depth_ops: None`) so this binding is legal alongside it.
@group(5) @binding(4) var sdf_shadow_depth: texture_depth_2d;
// Dynamic POINT-light cube-array shadow depth (Depth32Float, `CUBE_COUNT × 6`
// layers, `slot*6 + face`). Sampled by world-direction vector via
// `textureSampleCompareLevel` with `spot_shadow_compare` (the same `Less`
// comparison sampler — the cube path reuses it). Bound but NOT sampled by the
// fog volume pass (shared group-5 BGL stays layout-identical). See
// `lighting/cube_shadow.rs` and context/lib/rendering_pipeline.md §7.1.
//
// The `// CUBE_SHADOW_BINDING` tag marks this line for the no-cube shader
// variant: on an adapter without `CUBE_ARRAY_TEXTURES` the renderer strips this
// declaration (and neutralizes `sample_point_shadow` via the body markers below)
// before pipeline creation, so the shared group-5 BGL can omit binding 5. See
// `render::strip_point_shadow_cube`.
@group(5) @binding(5) var point_shadow_cube: texture_depth_cube_array; // CUBE_SHADOW_BINDING

// Group 6 — lightmap block table, VERTEX only. One entry per
// `WorldVertex::lightmap_block` (block id + 1, 0 = no lightmap): the lightmap
// word (lightmap, plane A and plane B addresses, then extent and flags) and
// the mask word (plane A's and plane B's own extents). Layout:
// `postretro_render_cpu::lightmap_pool::BlockTableEntry`. The vertex stage
// reads one entry per vertex and hands the fragment stage flat varyings, so no
// fragment binding is spent.
struct LightmapBlockEntry {
    lightmap: vec4<u32>,
    mask: vec4<u32>,
};
@group(6) @binding(0) var<storage, read> lightmap_block_table: array<LightmapBlockEntry>;


struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) base_uv: vec2<f32>,
    @location(2) normal_oct: vec2<u32>,
    @location(3) tangent_packed: vec2<u32>,
    // Block-local unorm UV over the lightmap cell block's extent.
    @location(4) lightmap_uv_packed: vec2<u32>,
    // (lightmap block id + 1, animated block id + 1; 0 = none) from one
    // Uint16x2 attribute.
    @location(5) lightmap_block_ids: vec2<u32>,
    // The vertex's face owners from the second, forward-only vertex buffer
    // (one Uint16x4): compact static spec-light indices, 0xFFFF = empty.
    @location(6) spec_owners: vec4<u32>,
    // The face's lightmap-to-mask texel offset from the same buffer: i16 x
    // (low half) and i16 y (high half) in one Uint32; 0 on an unowned face.
    @location(7) mask_offset: u32,
    // The face's emissive volume index + 1 (0 = none) from the third,
    // forward-only vertex buffer.
    @location(8) emissive_volume: u32,
};

struct VertexOutput {
    // `@invariant` keeps clip-space Z bit-exact with depth_prepass.wgsl so
    // the `depth_compare: Equal` test doesn't miss fragments due to FMA
    // reassociation drift on some GPUs. See rendering_pipeline.md §7.2.
    @invariant @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) world_tangent: vec3<f32>,
    @location(3) bitangent_sign: f32,
    @location(4) world_position: vec3<f32>,
    // Block-local lightmap texel: the block-local UV times the block extent.
    // The static and animated lookups both add integer offsets to it.
    @location(5) lightmap_texel: vec2<f32>,
    // Pool layer (low 16 bits) and block-table flags (high 16 bits).
    @location(6) @interpolate(flat) lightmap_layer_flags: u32,
    @location(7) @interpolate(flat) animated_block: u32,
    // Pool offset (xy) and block extent (zw), in pool texels.
    @location(8) @interpolate(flat) lightmap_rect: vec4<u32>,
    // Face owners, whole per face: every vertex of a face carries the same
    // entry, so flat interpolation never blends two faces' owners.
    @location(9) @interpolate(flat) spec_owners: vec4<u32>,
    // The mask path's words, packed: plane A and plane B pool addresses, then
    // each plane's own extent. Only the mask path decodes them.
    @location(10) @interpolate(flat) lightmap_mask: vec4<u32>,
    // The face's lightmap-to-mask texel offset, packed as on the owner stream.
    @location(11) @interpolate(flat) mask_offset: u32,
    // The face's emissive volume table entry, whole per face like the owners.
    @location(12) @interpolate(flat) emissive_volume: u32,
};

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

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = uniforms.view_proj * vec4<f32>(in.position, 1.0);
    out.uv = in.base_uv;
    out.world_position = in.position;

    out.world_normal = oct_decode(in.normal_oct);

    // Strip sign bit from v-component, remap 15-bit to 16-bit range.
    let sign_bit = in.tangent_packed.y & 0x8000u;
    let v_15bit = in.tangent_packed.y & 0x7FFFu;
    let v_16bit = v_15bit * 65535u / 32767u;
    out.world_tangent = oct_decode(vec2<u32>(in.tangent_packed.x, v_16bit));
    out.bitangent_sign = select(-1.0, 1.0, sign_bit != 0u);

    let lightmap_uv = vec2<f32>(
        f32(in.lightmap_uv_packed.x) / 65535.0,
        f32(in.lightmap_uv_packed.y) / 65535.0,
    );
    let block = resolve_lightmap_block(in.lightmap_block_ids.x, lightmap_uv);
    out.lightmap_texel = block.texel;
    out.lightmap_layer_flags = block.layer_flags;
    out.lightmap_rect = block.rect;
    out.lightmap_mask = block.mask;
    out.animated_block = in.lightmap_block_ids.y;
    out.spec_owners = in.spec_owners;
    out.mask_offset = in.mask_offset;
    out.emissive_volume = in.emissive_volume;

    return out;
}

// Current bakes store octahedral directions in Rg8Unorm; legacy Rgba8Unorm
// input remains accepted. Both store components in rg, sampled as 0..1 here.
fn decode_lightmap_direction(enc: vec4<f32>) -> vec3<f32> {
    let ox = enc.r * 2.0 - 1.0;
    let oy = enc.g * 2.0 - 1.0;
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

// Cone falloff from pre-baked cos cutoffs (static `SpecLight` path). Non-spot
// lights pack cos_inner = 1, cos_outer = -1 so this returns 1.0 everywhere.
fn cone_attenuation_cos(L: vec3<f32>, aim: vec3<f32>, cos_inner: f32, cos_outer: f32) -> f32 {
    let cos_angle = dot(-L, aim);
    return smoothstep(cos_outer, cos_inner, cos_angle);
}

// The runtime shadow-map samplers — `sample_spot_shadow` (spot 2D-array PCF) and
// `sample_point_shadow` (point cube-array PCF), plus their bias/resolution
// constants (`SPOT_SHADOW_PCF_RADIUS`, `CUBE_NEAR_CLIP`, `CUBE_FACE_RESOLUTION`,
// `POINT_SHADOW_DEPTH_BIAS`) and the `cube_face_ndc_depth` reconstruction — live
// in `shadow_sample.wgsl`, concatenated after this source at pipeline-build time
// (render/pipeline_layout.rs `SHADER_SOURCE`). The snippet declares no bindings:
// it reads the group-5 `spot_shadow_depth`, `spot_shadow_compare`,
// `light_space_matrices`, and `point_shadow_cube` declared above by lexical name.
// The no-cube body markers around `sample_point_shadow`'s body travel WITH the
// moved body into the snippet, so `strip_point_shadow_cube` still neutralizes it
// in the composed source on no-`CUBE_ARRAY_TEXTURES` adapters; the
// `// CUBE_SHADOW_BINDING` binding declaration stays here (a binding, not a
// helper). (This comment deliberately avoids the literal body-marker tokens so
// the strip's post-condition — no marker survives — holds on the composed
// source.)

// The depth-aware octahedral irradiance sampler lives in `sh_sample.wgsl`,
// concatenated after this source at pipeline-build time
// (render/pipeline_layout.rs `SHADER_SOURCE`). It reads the composed atlas,
// filtering sampler, depth moments, and grid metadata declared above by
// lexical name. The helper gets invalid (in-wall) status from the carried
// word, downweights backfacing probes, applies moment visibility, and
// renormalizes survivors.

// Normal-offset wrapper. Biases the lookup toward the lit side and derives the
// grid index / sub-cell fraction, then defers the corrected 8-corner blend to
// the shared helper with backface rejection enabled (forward-only). The
// geometric mesh normal keys the backface test; the (possibly normal-mapped)
// shading normal drives the octahedral direction lookup.
// `offset_normal` is the direction the lookup is biased along; `shading_normal`
// is the direction the irradiance is evaluated for. They are separate because
// Surface Depth's side-wall normal points ALONG the surface (it is
// perpendicular to the surface NORMAL, lying in the tangent plane): biasing
// along it would slide the lookup sideways across the floor instead of lifting
// it off the surface, which is the opposite of what the bias is for. Callers
// with no carve pass the same normal for both, which is the historical
// behaviour byte for byte.
fn sample_sh_indirect(
    world_pos: vec3<f32>,
    shading_normal: vec3<f32>,
    offset_normal: vec3<f32>,
    geo_normal: vec3<f32>,
) -> vec3<f32> {
    if sh_grid.has_sh_volume == 0u {
        return vec3<f32>(0.0);
    }

    // Bias the lookup toward the lit side by offsetting along the surface
    // normal. Reduces SH bleed across thin walls.
    const SH_NORMAL_OFFSET_M: f32 = 0.1;
    let offset_world = world_pos + offset_normal * SH_NORMAL_OFFSET_M * sh_grid.cell_size;
    let gdims_u = sh_grid.grid_dimensions;
    let gdims_f = max(vec3<f32>(gdims_u) - vec3<f32>(1.0), vec3<f32>(0.0));
    let cell_coord = (offset_world - sh_grid.grid_origin) /
        max(sh_grid.cell_size, vec3<f32>(1.0e-6));
    let gf = clamp(cell_coord, vec3<f32>(0.0), gdims_f);
    let gi = vec3<u32>(floor(gf));
    let gfrac = fract(gf);

    return sample_sh_indirect_corners_depth_aware(
        gi,
        gfrac,
        offset_world,
        shading_normal,
        geo_normal,
        SH_BACKFACE_HARD,
        sh_grid.probe_occlusion != 0u,
    );
}

// Post Retro sample. Reconstructs the texel grid in UV space — warping the
// sample point toward the nearest texel center and antialiasing only the seam
// between texels (the `fwidth(uv_tex)`-wide transition band) — then samples
// through the hardware-anisotropic sampler. Keeps texels crisp up close while
// the linear+aniso sampler antialiases seams and kills grazing-angle shimmer.
//
// Reconstruction is per-slot because slots (diffuse / normal / specular) can
// differ in resolution, so `dims` must come from the texture being sampled.
//
// The reconstruction itself is `post_retro_texel_uv` (`material_shading.wgsl`),
// which the pixel-style specular point maps to world.
//
// CRITICAL: the warped UV only shifts the sample point; the ORIGINAL
// `ddx`/`ddy` are passed to textureSampleGrad so mip selection and the
// hardware-aniso footprint track the true screen-space pixel footprint. Taking
// derivatives of the warped UV instead would collapse the footprint at seams
// and break mip/aniso selection.
fn sample_post_retro(tex: texture_2d<f32>, samp: sampler, uv: vec2<f32>,
                     ddx: vec2<f32>, ddy: vec2<f32>) -> vec4<f32> {
    let dims = vec2<f32>(textureDimensions(tex, 0));
    let uv_recon = post_retro_texel_uv(uv, dims, ddx, ddy);
    return textureSampleGrad(tex, samp, uv_recon, ddx, ddy);
}

// Per-slot diffuse/specular dispatch. Samples through the hardware-anisotropic
// sampler with the in-shader texel-grid reconstruction in `sample_post_retro`.
fn sample_color(tex: texture_2d<f32>, uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>) -> vec4<f32> {
    return sample_post_retro(tex, aniso_sampler, uv, ddx, ddy);
}

// Depth-aware 2×2 bilateral upsample of the half-res SDF shadow factor at
// the current fragment. Returns the per-channel sampled factor: R/G/B/A carry
// the K=4 per-light SDF visibility slices (slice i → channel i, matching
// `sdf_shadow.wgsl`). `slice_for_visibility` maps a selection slot to its channel.
// Re-derived locally — the fog_composite upsample was reverted in commit
// f50314d for perf; see
// `context/plans/done/sdf-static-occluder-shadows/research.md`.
//
// Approach:
//   1. Map the fragment's pixel coord (`frag_pos`) into half-res space. The
//      4 nearest half-res taps are the integer neighbours of the projected
//      half-res coordinate.
//   2. Each tap contributes with the standard bilinear weight (from the
//      sub-pixel fraction) times an `exp(-|Δdepth|/sigma)` depth weight.
//      The depth at a tap is the full-res depth at the tap's half-res
//      center mapped back to full-res — same lookup the SDF pass used when
//      it wrote the factor, so the bilateral preserves true scene edges.
//   3. Renormalize by the summed weights; degenerate (all-zero) cases fall
//      back to the nearest-tap value so the multiply stays sane in tiny
//      surfaces where every weight collapses.
//
// Why `textureLoad` rather than a hardware bilinear sampler: the half-res
// target is `Rgba8Unorm` and `sdf_shadow_depth` is `Depth32Float`; both are
// typed as non-filterable in the group-5 BGL so a sampler would buy nothing
// here, and the bilateral weights are computed explicitly anyway.
fn upsample_shadow_factor(frag_xy: vec2<f32>, frag_depth: f32) -> vec4<f32> {
    let depth_dims_u = textureDimensions(sdf_shadow_depth);
    let depth_dims = vec2<f32>(depth_dims_u);
    let half_dims_u = textureDimensions(sdf_shadow_factor);
    let half_dims = vec2<f32>(half_dims_u);

    // Full-res → half-res projection. The SDF pass used `(half_xy + 0.5) *
    // (depth/half)` to sample the depth texture; invert that here so each
    // full-res fragment finds its 2×2 half-res neighbours.
    let half_uv = (frag_xy / depth_dims) * half_dims;
    let h_floor = floor(half_uv - 0.5);
    let frac = clamp(half_uv - 0.5 - h_floor, vec2<f32>(0.0), vec2<f32>(1.0));

    // The 4 half-res taps. Clamp to the texture bounds so an edge fragment
    // duplicates the boundary tap rather than wrapping.
    let h_max = vec2<f32>(half_dims) - vec2<f32>(1.0);
    let h00 = vec2<i32>(clamp(h_floor, vec2<f32>(0.0), h_max));
    let h10 = vec2<i32>(clamp(h_floor + vec2<f32>(1.0, 0.0), vec2<f32>(0.0), h_max));
    let h01 = vec2<i32>(clamp(h_floor + vec2<f32>(0.0, 1.0), vec2<f32>(0.0), h_max));
    let h11 = vec2<i32>(clamp(h_floor + vec2<f32>(1.0, 1.0), vec2<f32>(0.0), h_max));

    let s00 = textureLoad(sdf_shadow_factor, h00, 0);
    let s10 = textureLoad(sdf_shadow_factor, h10, 0);
    let s01 = textureLoad(sdf_shadow_factor, h01, 0);
    let s11 = textureLoad(sdf_shadow_factor, h11, 0);

    // Depth at each tap — same `half→full` mapping the SDF pass used when it
    // wrote the factor, so the bilateral preserves the exact scene edges the
    // half-res shadow respects.
    let scale = depth_dims / half_dims;
    let d_max = depth_dims - vec2<f32>(1.0);
    let d00 = textureLoad(sdf_shadow_depth, vec2<i32>(clamp((vec2<f32>(h00) + vec2<f32>(0.5)) * scale, vec2<f32>(0.0), d_max)), 0);
    let d10 = textureLoad(sdf_shadow_depth, vec2<i32>(clamp((vec2<f32>(h10) + vec2<f32>(0.5)) * scale, vec2<f32>(0.0), d_max)), 0);
    let d01 = textureLoad(sdf_shadow_depth, vec2<i32>(clamp((vec2<f32>(h01) + vec2<f32>(0.5)) * scale, vec2<f32>(0.0), d_max)), 0);
    let d11 = textureLoad(sdf_shadow_depth, vec2<i32>(clamp((vec2<f32>(h11) + vec2<f32>(0.5)) * scale, vec2<f32>(0.0), d_max)), 0);

    // Bilinear weights from the sub-pixel fraction.
    let bw00 = (1.0 - frac.x) * (1.0 - frac.y);
    let bw10 = frac.x * (1.0 - frac.y);
    let bw01 = (1.0 - frac.x) * frac.y;
    let bw11 = frac.x * frac.y;

    // Depth weight: exponential falloff with a sigma scaled by the
    // fragment's own depth so far geometry (where small Δdepth still flags a
    // true edge) doesn't blur shadows across silhouettes. The 0.05 ratio
    // matches the half-res sample step the SDF pass uses.
    let sigma = max(frag_depth * 0.05, 1.0e-4);
    let dw00 = exp(-abs(d00 - frag_depth) / sigma);
    let dw10 = exp(-abs(d10 - frag_depth) / sigma);
    let dw01 = exp(-abs(d01 - frag_depth) / sigma);
    let dw11 = exp(-abs(d11 - frag_depth) / sigma);

    let w00 = bw00 * dw00;
    let w10 = bw10 * dw10;
    let w01 = bw01 * dw01;
    let w11 = bw11 * dw11;
    let w_sum = w00 + w10 + w01 + w11;

    // Degenerate sum — all 4 taps rejected by the depth weight. Fall back to
    // the nearest tap (by bilinear fraction) so the multiply stays sane on
    // silhouettes where every neighbour spans a depth discontinuity.
    if (w_sum <= 1.0e-6) {
        if (frac.x < 0.5 && frac.y < 0.5) { return s00; }
        if (frac.x >= 0.5 && frac.y < 0.5) { return s10; }
        if (frac.x < 0.5 && frac.y >= 0.5) { return s01; }
        return s11;
    }

    let inv = 1.0 / w_sum;
    return (s00 * w00 + s10 * w10 + s01 * w01 + s11 * w11) * inv;
}

// Map a K-selection slot (0..SDF_SELECT_K) to its visibility channel in the
// upsampled factor. Matches `sdf_shadow.wgsl`'s write layout exactly: slice i →
// channel i (slot 0 → R, 1 → G, 2 → B, 3 → A). The visibility pass and this
// reader must agree by construction — this is the same mapping documented at
// `sdf_shadow.wgsl`'s K-slice channel assignment.
fn slice_for_visibility(factor: vec4<f32>, slot: u32) -> f32 {
    switch slot {
        case 0u: { return factor.r; }
        case 1u: { return factor.g; }
        case 2u: { return factor.b; }
        default: { return factor.a; } // slot 3
    }
}

// Static-light entity-shadow receipt on world geometry. Normal mode subtracts
// this union term from baked static direct; mode 5 visualizes the subtraction
// magnitude so baked-vs-runtime darker-wins checks are repeatable.
const SHADOWMASK_VISUALIZE_MODE: u32 = 5u;
const SHADOWMASK_RAW_POOL_VISIBILITY_MODE: u32 = 6u;
const SHADOWMASK_INVALID_INDEX_VALUE: f32 = -1.0;
const SHADOWMASK_POOL_SPOT: u32 = 0u;
const SHADOWMASK_POOL_CUBE: u32 = 1u;
const SHADOWMASK_POOL_SPOT_VALUE: f32 = 0.0;
const SHADOWMASK_POOL_CUBE_VALUE: f32 = 1.0;
const SHADOWMASK_SPOT_SLOT_COUNT: u32 = 96u;
const SHADOWMASK_CUBE_SLOT_COUNT: u32 = 6u;
const SHADOWMASK_EPS: f32 = 1.0e-4;
const SHADOWMASK_NDOTL_EPS: f32 = 1.0e-2;
const SHADOWMASK_META_VEC4S_PER_RECORD: u32 = 2u;
// World receivers never appear in a promoted map, so offsetting them could
// move a sample into an entity silhouette.
const SHADOWMASK_UNION_RECEIVER_BIAS_SCALE: f32 = 0.0;

struct ShadowmaskDirect {
    value: vec3<f32>,
    valid: u32,
};

struct ShadowmaskUnion {
    subtraction: vec3<f32>,
    raw_pool_visibility: f32,
};

fn shadowmask_channel_value(mask: vec4<f32>, channel: u32) -> f32 {
    switch channel {
        case 0u: { return mask.r; }
        case 1u: { return mask.g; }
        case 2u: { return mask.b; }
        case 3u: { return mask.a; }
        // Callers pass 0..SPEC_OWNER_CHANNELS-1; the lit default is not a contract.
        default: { return 1.0; }
    }
}

// `sample_shadowmask_atlas` lives in `lightmap_sample.wgsl` (see the group-4
// bindings above).

// An empty channel in a face's owner entry (`SHADOWMASK_OWNER_EMPTY` in
// `level-format`). Owners ascend and empties trail, so the first empty ends
// the entry.
const SPEC_OWNER_EMPTY: u32 = 0xFFFFu;
const SPEC_OWNER_CHANNELS: u32 = 4u;
const SPEC_LIGHT_TYPE_DIRECTIONAL: u32 = 2u;
// `Uniforms.spec_shadowmask_flags` bits; `SPEC_SHADOWMASK_FLAG_*` in
// render-cpu's `frame_uniforms.rs`.
const SPEC_SHADOWMASK_FLAG_FORCE_ONE: u32 = 1u;
const SPEC_SHADOWMASK_FLAG_MASK_PRESENT: u32 = 2u;
const SPEC_SHADOWMASK_FLAG_STYLE_SMOOTH: u32 = 4u;

// The mod's specular style (`render.specular.style`): set for smooth, so a
// zeroed word reads the default pixel style.
fn specular_style_smooth() -> bool {
    return (uniforms.spec_shadowmask_flags & SPEC_SHADOWMASK_FLAG_STYLE_SMOOTH) != 0u;
}

// Dev toggle: every owner reads its mask channel as fully visible.
fn spec_shadowmask_forced_one() -> bool {
    return (uniforms.spec_shadowmask_flags & SPEC_SHADOWMASK_FLAG_FORCE_ONE) != 0u;
}

// Whether the level has id 42's masks. Clear for a level without id 42, a pool
// the renderer refused, and placeholder mode, whose all-visible placeholder
// must never read as an owner's mask.
fn static_spec_mask_present() -> bool {
    return (uniforms.spec_shadowmask_flags & SPEC_SHADOWMASK_FLAG_MASK_PRESENT) != 0u;
}

// Whether this fragment's face owners may read their mask channels: a bound
// mask at a resident block. A miss drops every owner, as it drops every other
// term the block holds. So does the no-lightmap entry, whose all-visible mask
// read is no owner's baked visibility.
fn static_spec_owners_readable(lightmap_layer_flags: u32) -> bool {
    return static_spec_mask_present() && lightmap_block_resident(lightmap_layer_flags);
}

// The mask channel `spec_idx` reads on this face: its position among the
// face's owners, or SPEC_OWNER_CHANNELS when it does not own the face.
fn shadowmask_owner_channel(owners: vec4<u32>, spec_idx: u32) -> u32 {
    for (var s: u32 = 0u; s < SPEC_OWNER_CHANNELS; s = s + 1u) {
        let owner = owners[s];
        if owner == SPEC_OWNER_EMPTY {
            break;
        }
        if owner == spec_idx {
            return s;
        }
    }
    return SPEC_OWNER_CHANNELS;
}

// A spec light's aim for loops that place every light at its origin: SDF
// diffuse and SDF specular, whose visibility slice is traced toward that
// origin. Only owner specular follows a directional light's packed aim; these
// loops keep the zero aim a directional light always carried here.
fn positional_cone_aim(sl: SpecLight) -> vec3<f32> {
    let directional = u32(round(sl.cone_dir_and_type.w)) == SPEC_LIGHT_TYPE_DIRECTIONAL;
    return select(sl.cone_dir_and_type.xyz, vec3<f32>(0.0), directional);
}

// One static light's world Blinn-Phong highlight before visibility. With
// `follow_aim` (face owners), a directional light shines along its packed aim,
// as its bake does, wherever its entity origin sits; a zero aim falls back to
// the bake's default straight down for both the light direction and the cone.
// Without it (the SDF selection), every light shines from its origin with
// `positional_cone_aim`, as its SDF diffuse and visibility trace place it.
fn world_static_light_specular(
    sl: SpecLight,
    world_pos: vec3<f32>,
    N: vec3<f32>,
    V: vec3<f32>,
    spec_exp: f32,
    spec_int: f32,
    follow_aim: bool,
) -> vec3<f32> {
    let range = sl.position_and_range.w;
    var L: vec3<f32>;
    var aim = positional_cone_aim(sl);
    var dist = 0.0;
    let directional = u32(round(sl.cone_dir_and_type.w)) == SPEC_LIGHT_TYPE_DIRECTIONAL;
    if follow_aim && directional {
        let packed = sl.cone_dir_and_type.xyz;
        aim = select(vec3<f32>(0.0, -1.0, 0.0), packed, dot(packed, packed) > 1.0e-12);
        L = -normalize(aim);
    } else {
        let to_light = sl.position_and_range.xyz - world_pos;
        dist = length(to_light);
        // Range is the tight per-light cutoff.
        if range > 0.0 && dist > range {
            return vec3<f32>(0.0);
        }
        L = to_light / max(dist, 0.0001);
    }
    if dot(N, L) <= 0.0 {
        return vec3<f32>(0.0);
    }
    let atten = select(1.0, light_eval_falloff(dist, range, u32(round(sl.cone_cos.w))), range > 0.0);
    let cone = cone_attenuation_cos(L, aim, sl.cone_cos.x, sl.cone_cos.y);
    return blinn_phong(L, V, N, sl.color_and_pad.xyz, spec_exp, spec_int) * (atten * cone);
}

// World static specular: the face's mask owners, each shadowed by the channel
// its position names, plus the fragment's SDF selection at its SDF visibility.
// No other static light adds world specular, so a light the bake found
// occluded can never shine through a wall (rendering_pipeline.md §4, Static
// specular ownership). `owners_readable` is false on a block miss, for the
// no-lightmap entry (a face with no lightmap block), and when no usable mask is
// bound; owners then add nothing.
fn world_static_specular(
    world_pos: vec3<f32>,
    N: vec3<f32>,
    V: vec3<f32>,
    spec_exp: f32,
    spec_int: f32,
    owners: vec4<u32>,
    mask: vec4<f32>,
    owners_readable: bool,
    sdf_sel: SdfLightSelection,
    sdf_factor: vec4<f32>,
    sdf_force_lit: bool,
) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    if owners_readable {
        let spec_len = arrayLength(&spec_lights);
        for (var s: u32 = 0u; s < SPEC_OWNER_CHANNELS; s = s + 1u) {
            let owner = owners[s];
            if owner == SPEC_OWNER_EMPTY {
                break;
            }
            let visibility = select(
                shadowmask_channel_value(mask, s),
                1.0,
                spec_shadowmask_forced_one(),
            );
            if owner >= spec_len || visibility <= 0.0 {
                continue;
            }
            sum = sum + world_static_light_specular(spec_lights[owner], world_pos, N, V, spec_exp, spec_int, true) * visibility;
        }
    }
    // An SDF light has no baked direct to follow; it keeps the positional
    // highlight its SDF diffuse and visibility slice share.
    for (var s: u32 = 0u; s < sdf_sel.count; s = s + 1u) {
        let visibility = select(slice_for_visibility(sdf_factor, s), 1.0, sdf_force_lit);
        sum = sum + world_static_light_specular(
            spec_lights[sdf_sel.indices[s]],
            world_pos,
            N,
            V,
            spec_exp,
            spec_int,
            false,
        ) * visibility;
    }
    return sum;
}

fn shadowmask_direct(
    sl: SpecLight,
    world_pos: vec3<f32>,
    mesh_n: vec3<f32>,
    bump_n: vec3<f32>,
) -> ShadowmaskDirect {
    var out: ShadowmaskDirect;
    out.value = vec3<f32>(0.0);
    out.valid = 0u;

    if u32(round(sl.cone_dir_and_type.w)) == 2u {
        return out;
    }
    let to_light = sl.position_and_range.xyz - world_pos;
    let dist = length(to_light);
    let range = sl.position_and_range.w;
    if range <= 0.0 || dist > range {
        return out;
    }
    let L = to_light / max(dist, 0.0001);
    let n_dot_l_mesh = max(dot(mesh_n, L), 0.0);
    let n_dot_l_bump = max(dot(bump_n, L), 0.0);
    let atten = light_eval_falloff(dist, range, u32(round(sl.cone_cos.w)));
    let cone = cone_attenuation_cos(L, sl.cone_dir_and_type.xyz, sl.cone_cos.x, sl.cone_cos.y);
    let direct_mesh = sl.color_and_pad.xyz * (atten * cone * n_dot_l_mesh);
    if dot(direct_mesh, direct_mesh) <= SHADOWMASK_EPS * SHADOWMASK_EPS {
        return out;
    }
    let bump_scale = min(n_dot_l_bump / max(n_dot_l_mesh, SHADOWMASK_NDOTL_EPS), 4.0);
    out.value = direct_mesh * bump_scale;
    out.valid = 1u;
    return out;
}

fn shadowmask_shadow_visibility(
    pool_kind: u32,
    slot: u32,
    sl: SpecLight,
    world_pos: vec3<f32>,
    mesh_n: vec3<f32>,
) -> f32 {
    if pool_kind == SHADOWMASK_POOL_SPOT {
        if slot >= SHADOWMASK_SPOT_SLOT_COUNT {
            return 1.0;
        }
        let light_proj = light_space_matrices.m[slot];
        return sample_spot_shadow(
            slot,
            sl.position_and_range.xyz,
            world_pos,
            mesh_n,
            SHADOWMASK_UNION_RECEIVER_BIAS_SCALE,
            light_proj,
        );
    }
    if pool_kind == SHADOWMASK_POOL_CUBE {
        if slot >= SHADOWMASK_CUBE_SLOT_COUNT {
            return 1.0;
        }
        return sample_point_shadow(
            slot,
            sl.position_and_range.xyz,
            world_pos,
            mesh_n,
            SHADOWMASK_UNION_RECEIVER_BIAS_SCALE,
            sl.position_and_range.w,
        );
    }
    return 1.0;
}

fn shadowmask_attenuation(baked_vis: f32, entity_vis: f32) -> f32 {
    return baked_vis * (1.0 - entity_vis);
}

// A promoted light subtracts only where it owns the face: its baked
// visibility is the channel its owner position names. A light that does not
// own the face has no channel there and subtracts nothing.
fn shadowmask_union_subtraction(
    world_pos: vec3<f32>,
    lightmap_texel: vec2<f32>,
    lightmap_layer_flags: u32,
    lightmap_mask: vec4<u32>,
    mask_offset: u32,
    mesh_n: vec3<f32>,
    bump_n: vec3<f32>,
    owners: vec4<u32>,
) -> ShadowmaskUnion {
    var out: ShadowmaskUnion;
    out.subtraction = vec3<f32>(0.0);
    // White means no eligible promoted light covers this receiver.
    out.raw_pool_visibility = 1.0;
    let promoted_start = min(
        uniforms.light_count + animated_baked_light_tail_count(),
        uniforms.total_light_count,
    );
    if uniforms.total_light_count <= promoted_start {
        return out;
    }
    // No mask bound, no channel to read: no light subtracts.
    if !static_spec_mask_present() {
        return out;
    }
    // A face with no owner has no channel any light could read.
    if owners[0] == SPEC_OWNER_EMPTY {
        return out;
    }
    // Hoisted because every promoted light shares this fragment's lightmap
    // block and texel. A missed block reads zero, so no light subtracts.
    let mask = sample_shadowmask_atlas(
        lightmap_texel,
        lightmap_layer_flags,
        lightmap_mask,
        mask_offset,
    );
    let promoted_count = uniforms.total_light_count - promoted_start;
    let influence_len = arrayLength(&light_influence);
    let spec_len = arrayLength(&spec_lights);
    for (var p: u32 = 0u; p < promoted_count; p = p + 1u) {
        let influence_index = promoted_start + p;
        if influence_index >= influence_len {
            break;
        }
        let influence = light_influence[influence_index];
        let inf_radius = influence.w;
        if inf_radius <= 1.0e30 {
            let d = world_pos - influence.xyz;
            if dot(d, d) > inf_radius * inf_radius {
                continue;
            }
        }

        let meta_index = uniforms.total_light_count
            + animated_baked_light_tail_count() * SHADOWMASK_META_VEC4S_PER_RECORD
            + p * SHADOWMASK_META_VEC4S_PER_RECORD;
        if meta_index + 1u >= influence_len {
            break;
        }
        let meta0 = light_influence[meta_index];
        let meta1 = light_influence[meta_index + 1u];
        let spec_idx_value = meta0.z;
        let weight = clamp(meta0.w, 0.0, 1.0);
        let pool_kind_value = meta1.x;
        let slot_value = meta1.y;

        if weight <= 0.0 ||
           spec_idx_value <= SHADOWMASK_INVALID_INDEX_VALUE ||
           spec_idx_value >= f32(spec_len) {
            continue;
        }
        if pool_kind_value != SHADOWMASK_POOL_SPOT_VALUE && pool_kind_value != SHADOWMASK_POOL_CUBE_VALUE {
            continue;
        }
        if floor(spec_idx_value) != spec_idx_value ||
           floor(slot_value) != slot_value {
            continue;
        }

        let spec_idx = u32(spec_idx_value);
        let channel = shadowmask_owner_channel(owners, spec_idx);
        if channel == SPEC_OWNER_CHANNELS {
            continue;
        }
        let pool_kind = u32(pool_kind_value);
        let slot = u32(slot_value);
        let sl = spec_lights[spec_idx];
        let direct = shadowmask_direct(sl, world_pos, mesh_n, bump_n);
        if direct.valid == 0u {
            continue;
        }

        let baked_vis = shadowmask_channel_value(mask, channel);
        // A baked-dark channel cannot contribute to production attenuation.
        // Mode 6 still samples it to diagnose entity-only pool visibility.
        if uniforms.sdf_shadow_mode != SHADOWMASK_RAW_POOL_VISIBILITY_MODE &&
           baked_vis <= 0.0 {
            continue;
        }
        let shadow_map_vis = shadowmask_shadow_visibility(pool_kind, slot, sl, world_pos, mesh_n);
        // The raw-pool diagnostic follows the union's promoted-light coverage;
        // when several lights cover a receiver, the darkest map visibility wins.
        out.raw_pool_visibility = min(out.raw_pool_visibility, shadow_map_vis);
        out.subtraction = out.subtraction + direct.value * shadowmask_attenuation(baked_vis, shadow_map_vis) * weight;
    }
    return out;
}

// One forward fragment's shading: the colour fs_main writes, and its static
// diffuse D_static (albedo x (ambient floor + SH indirect + static direct
// after the shadowmask subtraction)), which only the glossy overlay's second
// output reads (rendering_pipeline.md §7.3a, Glossy world faces). Every
// forward entry shares this, so fs_main's colour is computed exactly as before
// and the static diffuse is dead code there.
//
// `highlight` is the Blinn-Phong highlight forward adds to the colour (the
// untinted specular times albedo plus the tinted specular), which only the
// floor layer's highlight-free outputs leave out (rendering_pipeline.md
// §7.3a, Glossy world faces, Floors); dead code in every other entry.
struct ForwardShaded {
    colour: vec4<f32>,
    static_diffuse: vec3<f32>,
    highlight: vec3<f32>,
};

// fs_main_static_diffuse's two targets: scene colour, then D_static.
struct ForwardStaticDiffuseOutput {
    @location(0) colour: vec4<f32>,
    @location(1) static_diffuse: vec4<f32>,
};

// The floor layer's forms add the highlight-free colour at location 2, after
// D_static's location 1, which glossy buckets write and every other bucket
// masks.
struct ForwardHighlightFreeOutput {
    @location(0) colour: vec4<f32>,
    @location(2) highlight_free: vec4<f32>,
};

struct ForwardStaticDiffuseHighlightFreeOutput {
    @location(0) colour: vec4<f32>,
    @location(1) static_diffuse: vec4<f32>,
    @location(2) highlight_free: vec4<f32>,
};

// The always-run entry: one colour output, the static diffuse unwritten.
@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return forward_shade(in).colour;
}

// Glossy buckets on a level with glossy faces at a reflection tier above off:
// the same colour, plus D_static for the overlay to subtract.
@fragment
fn fs_main_static_diffuse(in: VertexOutput) -> ForwardStaticDiffuseOutput {
    let shaded = forward_shade(in);
    return ForwardStaticDiffuseOutput(shaded.colour, vec4<f32>(shaded.static_diffuse, 0.0));
}

// The colour with forward's highlight left out, the floor layer's source: the
// difference is taken in f32, so it carries the colour's own rounding alone,
// and floored at 0 against that rounding.
fn forward_highlight_free(shaded: ForwardShaded) -> vec4<f32> {
    return vec4<f32>(max(shaded.colour.rgb - shaded.highlight, vec3<f32>(0.0)), shaded.colour.a);
}

// Every non-glossy bucket at a tier that runs the floor layer: the same
// colour, D_static masked, and the highlight-free colour.
@fragment
fn fs_main_highlight_free(in: VertexOutput) -> ForwardHighlightFreeOutput {
    let shaded = forward_shade(in);
    return ForwardHighlightFreeOutput(shaded.colour, forward_highlight_free(shaded));
}

// Glossy buckets at a tier that runs the floor layer: the same colour,
// D_static, and the highlight-free colour.
@fragment
fn fs_main_static_diffuse_highlight_free(in: VertexOutput) -> ForwardStaticDiffuseHighlightFreeOutput {
    let shaded = forward_shade(in);
    return ForwardStaticDiffuseHighlightFreeOutput(
        shaded.colour,
        vec4<f32>(shaded.static_diffuse, 0.0),
        forward_highlight_free(shaded),
    );
}

fn forward_shade(in: VertexOutput) -> ForwardShaded {
    // UV footprint derivatives — computed once here in uniform control flow.
    // WGSL requires dpdx/dpdy to be called from uniform control flow, so they
    // are hoisted out of the per-slot sampling helpers and handed to
    // textureSampleGrad as explicit gradients before conditional texture reads.
    let ddx = dpdx(in.uv);
    let ddy = dpdy(in.uv);
    // World-space footprint of the same fragment. Surface Depth marches in
    // METERS and needs world-units-per-UV-unit to reach UV space; taking it
    // here keeps every derivative in uniform control flow, which the naga
    // uniformity test enforces. The march itself calls no derivative.
    let ddx_world = dpdx(in.world_position);
    let ddy_world = dpdy(in.world_position);

    let mesh_n = normalize(in.world_normal);

    let view_vector = uniforms.camera_position - in.world_position;
    let view_distance = length(view_vector);
    // normalize(), not a divide by `view_distance`: this runs with Surface
    // Depth on or off, and v/sqrt(dot(v,v)) is not required to round to the
    // same bits as the rsqrt normalize() lowers to. Keeping it exact is what
    // makes Off byte-identical to the pre-Surface-Depth render.
    let V = normalize(view_vector);

    // Surface Depth: march the surface map's height channel and shade the texel
    // face this pixel's view ray actually lands on. When the march is inactive
    // — flat material, no `_h.png` sibling (the has-depth bit is clear), faded
    // out, degenerate UV chart, edge-on fragment — it returns
    // `in.uv`, `in.world_position` and the geometric normal unchanged, so
    // everything below is the pre-Surface-Depth path exactly.
    //
    // It shifts `base_uv` ONLY. `in.lightmap_texel` is never offset: lightmap
    // charts carry just CHART_PADDING_TEXELS = 2 of gutter.
    let depth = surface_depth_resolve(
        in.uv,
        in.world_position,
        mesh_n,
        V,
        view_distance,
        ddx,
        ddy,
        ddx_world,
        ddy_world,
    );
    let shade_uv = depth.uv;

    let base_color = sample_color(base_texture, shade_uv, ddx, ddy);

    // Tangent-space normal map + TBN construction. The neutral placeholder
    // (127, 127, 255, 255) decodes to ~(0, 0, 1), which TBN transforms back
    // to the mesh normal — surfaces without `_n.png` are identical to the
    // pre-bump path.
    let n_ts = sample_normal(t_normal, shade_uv, ddx, ddy);
    let N_bump = reconstruct_tbn_normal(mesh_n, in.world_tangent, in.bitangent_sign, n_ts);
    // The DDA face normal replaces the shading normal. The normal map still
    // applies on TOP faces; a side wall uses the exact axis normal, which no
    // authored map should soften. `mesh_n` stays the GEOMETRIC normal and is
    // what the shadow-map receiver bias below must keep using — this normal is
    // far bumpier than a normal map and would wobble shadow boundaries.
    let N_shade = select(depth.normal, N_bump, depth.hit_top);

    const LIGHT_TERM_AMBIENT_FLOOR: u32 = 0x01u;
    const LIGHT_TERM_INDIRECT_STATIC: u32 = 0x02u;
    const LIGHT_TERM_INDIRECT_ANIMATED: u32 = 0x04u;
    const LIGHT_TERM_BAKED_DIRECT_STATIC: u32 = 0x08u;
    const LIGHT_TERM_BAKED_DIRECT_ANIMATED: u32 = 0x10u;
    const LIGHT_TERM_DYNAMIC_DIRECT: u32 = 0x20u;
    const LIGHT_TERM_SPECULAR: u32 = 0x40u;
    let light_terms = uniforms.light_term_mask;
    let use_ambient_floor = (light_terms & LIGHT_TERM_AMBIENT_FLOOR) != 0u;
    let use_indirect = (light_terms & (LIGHT_TERM_INDIRECT_STATIC | LIGHT_TERM_INDIRECT_ANIMATED)) != 0u;
    let use_baked_direct_static = (light_terms & LIGHT_TERM_BAKED_DIRECT_STATIC) != 0u;
    let use_baked_direct_animated = (light_terms & LIGHT_TERM_BAKED_DIRECT_ANIMATED) != 0u;
    let use_specular = (light_terms & LIGHT_TERM_SPECULAR) != 0u;
    let use_dynamic = (light_terms & LIGHT_TERM_DYNAMIC_DIRECT) != 0u;

    var indirect = vec3<f32>(0.0);
    if use_indirect {
        indirect = sample_sh_indirect(in.world_position, N_shade, N_bump, mesh_n)
            * uniforms.indirect_scale;
    }
    // Depth-derived ambient occlusion, on the INDIRECT term ONLY and behind its
    // own LightTermMask bit so it toggles in isolation. SH probes sit at ~1 m
    // spacing and know nothing of the receiver's own geometry (§4), so
    // cobblestone-scale self-occlusion is a fact no other source owns — this is
    // not double-counting a light. The SH lookup itself stays on the true
    // surface position; only its magnitude is modulated.
    indirect = indirect * surface_depth_indirect_ao(depth, light_terms);

    // SDF static-occluder shadow factor. The four RGBA channels are the K = 4
    // per-light visibility slices consumed by the sdf diffuse loop below and
    // the SDF half of `world_static_specular`. `vec4(1.0)` when no SDF atlas
    // is loaded, so the multiply downstream is a no-op. `lm_irr` (baked-tag
    // lights) and `lm_anim` (animated-baked lights) carry their shadow baked
    // in — neither is SDF-multiplied, so the disjoint direct sets stay
    // additive with no re-weighting.
    var sdf_factor = vec4<f32>(1.0, 1.0, 1.0, 1.0);
    if uniforms.sdf_shadow_flags != 0u {
        sdf_factor = upsample_shadow_factor(in.clip_position.xy, in.clip_position.z);
    }
    // `SdfShadowMode::Off` (1) short-circuits the per-light SDF visibility to 1.0.
    let sdf_mode_off = uniforms.sdf_shadow_mode == 1u;

    // Static direct term: baked directional lightmap. NdotL is already folded
    // in by the baker — sampling gives correct static direct contribution for
    // a mesh-normal surface. A missed cell block (not resident) reads zero
    // irradiance and drops its shadowmask-gated terms; SH indirect and the
    // SDF-light terms stay.
    var static_direct = vec3<f32>(0.0);
    var shadowmask_union = vec3<f32>(0.0);
    var shadowmask_raw_pool_visibility = 1.0;
    if use_baked_direct_static || use_baked_direct_animated {
        // Irradiance + animated atlas filter bilinear (HW linear sampler at
        // binding 4) so baked penumbra ramps read as continuous gradients under
        // magnification. The direction channel below stays on the nearest
        // sampler (octahedral lerp ≠ slerp).
        var lm_irr = vec3<f32>(0.0);
        if use_baked_direct_static {
            lm_irr = sample_lightmap_irradiance(in.lightmap_texel, in.lightmap_layer_flags, in.lightmap_rect);
        }
        // Pre-shaded Lambert irradiance from the animated compose pre-pass. A
        // face without an animated block (id 0, or any id while the atlas is
        // inactive) contributes zero rather than sampling another block.
        var lm_anim = vec3<f32>(0.0);
        var anim_dir_sample = vec4<f32>(0.5, 1.0, 0.5, 0.0);
        let animated = animated_block_uv(in.lightmap_texel, in.animated_block);
        if use_baked_direct_animated && animated.found {
            lm_anim = sample_lightmap_animated(animated.uv, animated.page);
            anim_dir_sample = textureSample(
                animated_lm_direction,
                lightmap_sampler,
                animated.uv,
                i32(animated.page),
            );
        }

        // Bumped-Lambert correction: the baker pre-multiplied by mesh-normal NdotL
        // using the dominant incident direction. Divide out mesh NdotL and
        // remultiply with the shading normal's NdotL so the static term responds
        // to normal-map (and Surface Depth face) detail. lm_anim gets the same
        // correction below via its own fused animated dominant direction, so
        // style-animated lights respond to normal-map detail identically to
        // static ones.
        let dom = decode_lightmap_direction(sample_lightmap_direction(in.lightmap_texel, in.lightmap_layer_flags, in.lightmap_rect));
        let n_dot_l_mesh = max(dot(mesh_n, dom), 0.0);
        let n_dot_l_bump = max(dot(N_shade, dom), 0.0);
        // NDOTL_EPS is a tight cosine floor (~0.57° from grazing) — a divide-by-zero
        // guard, not a wide grazing-angle fade. It gates the correction off and floors
        // the ratio denominator so the bumped/mesh NdotL ratio can't blow up when the
        // dominant light is near-perpendicular to the mesh normal.
        const NDOTL_EPS: f32 = 1.0e-2;
        // Skip correction when irradiance is negligible — dominant direction is
        // unreliable for unlit texels.
        const LM_IRR_EPS: f32 = 1.0e-4;
        let use_correction = dot(lm_irr, lm_irr) >= LM_IRR_EPS * LM_IRR_EPS && n_dot_l_mesh > NDOTL_EPS;
        // Cap at 4.0: prevents unbounded spike when the shading normal tilts
        // toward the light on a near-backfacing mesh surface.
        let scale = select(1.0, min(n_dot_l_bump / max(n_dot_l_mesh, NDOTL_EPS), 4.0), use_correction);

        // Same bumped-Lambert correction for the animated term. The animated
        // direction atlas is octahedral in .rg (decoded by the shared
        // `decode_lightmap_direction`) with a coverage flag in .a; NDOTL_EPS floor
        // and 4.0 cap are shared with the static path. The compose pass clears
        // coverage to 0.0 for uncovered/canceling texels (oct decode of those
        // yields a valid-but-meaningless direction, so a NaN sentinel no longer
        // works) — the use_correction_anim gate reads .a to skip them. The
        // sample itself is hoisted above into the block lookup; faces without
        // an animated block keep the zero-coverage sentinel.
        let dom_anim = decode_lightmap_direction(anim_dir_sample);
        let n_dot_l_mesh_anim = max(dot(mesh_n, dom_anim), 0.0);
        let n_dot_l_bump_anim = max(dot(N_shade, dom_anim), 0.0);
        // Mirror the static gate: when lm_anim is ~zero (no animated weight maps or
        // dark this frame) the fused direction is unreliable, so leave the term as-is.
        const LM_ANIM_EPS: f32 = 1.0e-4;
        let anim_covered = anim_dir_sample.a > 0.5;
        let use_correction_anim = anim_covered && dot(lm_anim, lm_anim) >= LM_ANIM_EPS * LM_ANIM_EPS && n_dot_l_mesh_anim > NDOTL_EPS;
        let scale_anim = select(1.0, min(n_dot_l_bump_anim / max(n_dot_l_mesh_anim, NDOTL_EPS), 4.0), use_correction_anim);
        // Both `lm_irr` (baked-tag lights) and `lm_anim` (animated-baked lights)
        // carry their shadow baked in — neither is SDF-multiplied. The animated
        // shadow is occlusion-tested into the weight-map bake (`lm_anim`); the
        // retired runtime SDF factor was double-shadowing it. Shadow-map (enemy)
        // results never run through these factors — they carry their own
        // dynamic-occluder shadow in the dynamic-light loop below.
        static_direct = lm_irr * scale + lm_anim * scale_anim;
    }

    // K-selection of `sdf`-tagged lights for this fragment, computed ONCE and
    // shared by the per-light diffuse loop (below) and world static specular
    // (further down). Both terms of an `sdf` light must read the SAME
    // visibility slice, so they must read it off the SAME selection: a single
    // `select_sdf_lights` call pins slot i → light i → channel i for both.
    //
    // NOTE (Task 4 visual check): `select_sdf_lights` uses the interpolated
    // full-res world position; the half-res visibility pass reconstructs
    // position from half-res depth. Near a `chunk_grid` cell boundary the
    // two can select a different K-set — watch for boundary seam artifacts.
    let sdf_sel = select_sdf_lights(in.world_position);
    // Dev toggle: force visibility to 1.0 for the "no double-count" A/B
    // (forced-1.0 must match the pre-change render — disjoint sets mean the
    // additive sum is the only thing this loop introduces). `SdfShadowMode::Off`
    // also forces 1.0 so the sdf terms still land but unshadowed, mirroring the
    // baked-term Off behavior. Applies to BOTH diffuse and specular.
    let sdf_force_lit = uniforms.sdf_force_visibility_one != 0u || sdf_mode_off;

    // Per-light SDF diffuse (sdf-tagged static lights). Disjoint from `lm_irr`
    // /`lm_anim` by construction (the compiler excludes sdf lights from both
    // bake sets), so this is purely additive — no re-weighting. Multiplies each
    // selected light's Lambert diffuse by its upsampled visibility slice (slot i
    // → R/G/B/A via `slice_for_visibility`). It shares the baked-direct static
    // gate because it is that term's runtime shadow implementation.
    if use_baked_direct_static {
        for (var s: u32 = 0u; s < sdf_sel.count; s = s + 1u) {
            let sl = spec_lights[sdf_sel.indices[s]];
            let to_light = sl.position_and_range.xyz - in.world_position;
            let dist = length(to_light);
            let range = sl.position_and_range.w;
            if range > 0.0 && dist > range {
                continue;
            }
            let L = to_light / max(dist, 0.0001);
            let n_dot_l = dot(N_shade, L);
            if n_dot_l <= 0.0 {
                continue;
            }
            let atten = select(1.0, light_eval_falloff(dist, range, u32(round(sl.cone_cos.w))), range > 0.0);
            let cone = cone_attenuation_cos(L, positional_cone_aim(sl), sl.cone_cos.x, sl.cone_cos.y);
            let visibility = select(slice_for_visibility(sdf_factor, s), 1.0, sdf_force_lit);
            static_direct = static_direct + sl.color_and_pad.xyz * (n_dot_l * atten * cone * visibility);
        }
    }

    if use_baked_direct_static || uniforms.sdf_shadow_mode == SHADOWMASK_VISUALIZE_MODE || uniforms.sdf_shadow_mode == SHADOWMASK_RAW_POOL_VISIBILITY_MODE {
        let shadowmask = shadowmask_union_subtraction(
            in.world_position,
            in.lightmap_texel,
            in.lightmap_layer_flags,
            in.lightmap_mask,
            in.mask_offset,
            mesh_n,
            N_shade,
            in.spec_owners,
        );
        shadowmask_union = shadowmask.subtraction;
        shadowmask_raw_pool_visibility = shadowmask.raw_pool_visibility;
        if use_baked_direct_static {
            static_direct = max(static_direct - shadowmask_union, vec3<f32>(0.0));
        }
    }

    var total_light = select(vec3<f32>(0.0), vec3<f32>(uniforms.ambient_floor), use_ambient_floor)
        + indirect
        + static_direct;
    // The static share the glossy overlay's reflection re-shows; every term
    // added to `total_light` below (highlights, dynamic lights) stays out.
    let static_diffuse = base_color.rgb * total_light;

    var specular_sum = vec3<f32>(0.0);
    // A tinted texel's highlight, held out of the albedo multiply
    // (resource_management.md §4.7). Zero for an untinted texel, whose
    // highlight stays in `total_light` exactly as before tint existed.
    var tinted_specular = vec3<f32>(0.0);
    if use_specular {
        // One read of the slot: R intensity, B smoothness, A tint; the march
        // read its G channel.
        let spec_texel = specular_texel(
            sample_color(spec_texture, shade_uv, ddx, ddy),
            max(material.shininess, 1.0),
        );
        // World static specular is the face's owners plus the SDF selection,
        // never the chunk light list. Owners read their channels only from a
        // bound mask at a resident block: a refused, absent or placeholder
        // mask, or a block miss, drops every owner while the SDF selection
        // keeps its own visibility.
        let owners_readable = static_spec_owners_readable(in.lightmap_layer_flags);
        // Hoisted because every owner shares this fragment's lightmap block
        // and texel. Undo this if specular gains per-light UVs. A face with no
        // owner reads no mask.
        var specular_shadowmask = vec4<f32>(0.0);
        if owners_readable && in.spec_owners.x != SPEC_OWNER_EMPTY {
            specular_shadowmask = sample_shadowmask_atlas(
                in.lightmap_texel,
                in.lightmap_layer_flags,
                in.lightmap_mask,
                in.mask_offset,
            );
        }
        // Pixel style takes light direction, view direction, falloff, range
        // and cone from one point per albedo texel, on the true plane even
        // under a march; the mask, SDF visibility and SDF selection above stay
        // per pixel (rendering_pipeline.md §4, Texel-centre highlight).
        let spec_point = specular_texel_point(
            specular_style_smooth(),
            SpecularPoint(in.world_position, V),
            in.uv,
            shade_uv,
            in.world_position,
            uniforms.camera_position,
            vec2<f32>(textureDimensions(base_texture, 0)),
            ddx,
            ddy,
            ddx_world,
            ddy_world,
        );
        specular_sum = world_static_specular(
            spec_point.position,
            N_shade,
            spec_point.view,
            spec_texel.exponent,
            spec_texel.intensity,
            in.spec_owners,
            specular_shadowmask,
            owners_readable,
            sdf_sel,
            sdf_factor,
            sdf_force_lit,
        );
        if spec_texel.tinted {
            tinted_specular = specular_sum * specular_tint(base_color.rgb, spec_texel.tint);
            specular_sum = vec3<f32>(0.0);
        }
    }
    total_light = total_light + specular_sum;
    // What the colour below gains from the highlight: the untinted sum rides
    // the albedo multiply, the tinted one is added after it.
    let highlight = base_color.rgb * specular_sum + tinted_specular;

    let light_count = select(0u, uniforms.light_count, use_dynamic);
    // Surface Depth self-shadowing is budgeted: at most
    // `depth.shadow_light_budget` marches per fragment, spent on the first
    // contributing lights in loop order. The budget rides the per-material
    // uniform because the player's on/off switch turns it off by rewriting
    // that buffer — `Off` sends zero, and so does every flat fragment.
    var depth_shadow_marches: u32 = 0u;
    for (var i: u32 = 0u; i < light_count; i = i + 1u) {
        // Influence-volume early-out: pure optimization — no pixel change.
        // Keyed on the true surface position, like every other spatial index
        // here: a centimetre-scale carve must not move a fragment between
        // acceleration-structure cells.
        let influence = light_influence[i];
        let inf_radius = influence.w;
        if inf_radius <= 1.0e30 {
            let d = in.world_position - influence.xyz;
            if dot(d, d) > inf_radius * inf_radius {
                continue;
            }
        }

        let light = lights[i];
        let light_type = bitcast<u32>(light.position_and_type.w);
        let falloff_model = bitcast<u32>(light.color_and_falloff_model.w);

        // Scripted per-light animation. The all-zero descriptor is the
        // no-animation sentinel; a present inactive descriptor emits zero in
        // lockstep with compose. Active descriptors override brightness,
        // color, and (for spots) aim from the shared Catmull-Rom samples.
        let scripted_desc = scripted_light_descriptors[i];
        var effective_color = light.color_and_falloff_model.xyz;
        var effective_aim = light.direction_and_range.xyz;
        if scripted_desc.is_active != 0u {
            let cycle_t = animation_curve_t(
                scripted_desc.period,
                scripted_desc.phase,
                uniforms.time,
            );
            // Color curves set hue; the static light slot carries intensity.
            // Brightness curves multiply whichever color path is active.
            // Clamp non-negative: Catmull-Rom overshoot between keyframes can go
            // below zero, which would make an animated light emit negative,
            // sign-flipped (wrong-colored) light.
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

        var L: vec3<f32>;
        var attenuation: f32;

        switch light_type {
            case 0u: {
                // The DISPLACED hit position feeds direction and attenuation;
                // the shadow-map lookup below deliberately stays on the true
                // plane, which is the geometry the depth map was rendered from
                // and the geometry its receiver bias is tuned against.
                let to_light = light.position_and_type.xyz - depth.world_position;
                let dist = length(to_light);
                L = to_light / max(dist, 0.0001);
                attenuation = light_eval_falloff(dist, light.direction_and_range.w, falloff_model);

                // Dynamic point-light cube shadow. The cube slot rides in
                // `cone_angles_and_pad.w` (sentinel 0xFFFFFFFF = no slot, i.e.
                // the light was not ranked into the cube pool). A point light
                // without a slot keeps its normal unshadowed attenuation. The
                // multiply lives ONLY here in the world light loop — no lightmap
                // is touched, so a dynamic point light's direct term is shadowed
                // exactly once (same construction as the spot path).
                let cube_slot = bitcast<u32>(light.cone_angles_and_pad.w);
                if cube_slot != 0xFFFFFFFFu {
                    let shadow = sample_point_shadow(
                        cube_slot, light.position_and_type.xyz, in.world_position,
                        mesh_n, WORLD_RECEIVER_BIAS_SCALE, light.direction_and_range.w,
                    );
                    attenuation = attenuation * shadow;
                }
            }
            case 1u: {
                // Displaced for direction and attenuation, true plane for the
                // shadow map — same split as the point case above.
                let to_light = light.position_and_type.xyz - depth.world_position;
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

                let slot_index = bitcast<u32>(light.cone_angles_and_pad.z);
                if slot_index != 0xFFFFFFFFu {
                    let light_proj = light_space_matrices.m[slot_index];
                    let shadow = sample_spot_shadow(
                        slot_index, light.position_and_type.xyz, in.world_position,
                        mesh_n, WORLD_RECEIVER_BIAS_SCALE, light_proj,
                    );
                    attenuation = attenuation * shadow;
                }
            }
            default: {
                // Directional light (case 2u and any unknown discriminant).
                L = -effective_aim;
                attenuation = 1.0;
            }
        }

        // Gate a SIDE hit on the geometric plane as well as on its shading
        // normal. A side-wall normal is an exact +/-U or +/-V axis lying IN the
        // tangent plane, so `dot(N_shade, L) > 0` holds across half the
        // sub-plane hemisphere — a light behind opaque brush geometry would
        // otherwise light the carved face at full strength, with no shadow map
        // to stop it when the light won no slot. Top hits are left exactly as
        // they were: their normal is the normal-mapped one, which is what keeps
        // an uncarved fragment (and every fragment at `Off`) byte-identical.
        // `above_plane` is hoisted because the self-shadow gate below needs it
        // too: `surface_depth_light_visibility` returns 1.0 immediately when the
        // light is at or below the geometric plane, so without this term a
        // below-plane light on a TOP hit whose normal map tilts toward it passes
        // `contributes`, spends one of the two budget slots, and gets "lit" back
        // — leaving a later light that genuinely casts a shadow unmarched.
        let above_plane = dot(mesh_n, L) > 0.0;
        let plane_lit = depth.hit_top || above_plane;
        let NdotL = select(0.0, max(dot(N_shade, L), 0.0), plane_lit);
        // Surface Depth self-shadowing, against DYNAMIC lights only. The bake
        // knows nothing about dynamic bodies (§4), so this adds a fact no baked
        // source owns. There is deliberately no equivalent march against baked
        // static light: the lightmap owns static-onto-static occlusion at
        // 4 cm/texel and competing with it would risk no-double-counting.
        var depth_visibility = 1.0;
        // Spend the self-shadow budget only on lights that actually reach this
        // fragment. A spot in range but aimed elsewhere, or a scripted light
        // whose descriptor is present but inactive, has zero attenuation or
        // zero color: marching for it burns one of the two slots on a result
        // that is then multiplied by zero, and leaves the light that genuinely
        // casts the shadow unshadowed.
        let contributes = NdotL > 0.0
            && above_plane
            && attenuation > 0.0
            && dot(effective_color, vec3<f32>(1.0)) > 0.0;
        if depth.carved && contributes && depth_shadow_marches < depth.shadow_light_budget {
            depth_shadow_marches = depth_shadow_marches + 1u;
            depth_visibility = surface_depth_light_visibility(depth, L);
        }
        total_light = total_light + effective_color * attenuation * NdotL * depth_visibility;
    }

    // Texture strength × the face's volume factor. A texture with no glow
    // samples nothing and reads no table entry. An area-light face instead
    // draws its `_e` × its light's live glow, whatever its texture strength.
    var emissive = vec3<f32>(0.0);
    if in.emissive_volume >= AREA_GLOW_FIRST_ENTRY {
        let area_factor = area_glow_factor(emissive_volume_table.entries[in.emissive_volume]);
        emissive = sample_color(emissive_texture, shade_uv, ddx, ddy).rgb * area_factor;
    } else if material.emissive_strength > 0.0 {
        let volume_factor = emissive_volume_table.entries[in.emissive_volume].rgb;
        emissive = sample_color(emissive_texture, shade_uv, ddx, ddy).rgb
            * material.emissive_strength
            * volume_factor;
    }
    // The tinted highlight joins after the albedo multiply and the glow, so an
    // untinted fragment keeps the exact expression it had before tint.
    let rgb = base_color.rgb * total_light + emissive + tinted_specular;
    // `SdfShadowMode::Visualize` (2) replaces the shaded color with a
    // grayscale view of the first per-light visibility slice (R = slot 0,
    // the most-influential sdf light) — sampled through the same bilateral
    // upsample as the shading path. White = lit, black = fully occluded. When
    // no SDF atlas is loaded `sdf_factor` is `vec4(1.0)`, so Visualize on a
    // legacy PRL renders a flat white frame — self-documenting "nothing to
    // visualize".
    if uniforms.sdf_shadow_mode == 2u {
        let g = sdf_factor.r;
        return ForwardShaded(vec4<f32>(g, g, g, base_color.a), static_diffuse, vec3<f32>(0.0));
    }
    // TEMP DEBUG: SDF shadow path visualization (mode 3). The half-res pass
    // encoded the slot-0 trace OUTCOME as an RGB code (see `debug_trace_outcome`
    // in sdf_shadow.wgsl). Sample it directly with a NEAREST half-res tap —
    // NOT the per-light bilateral upsample, which would blend distinct outcome
    // codes into meaningless intermediate colors. Legend:
    //   BLUE          open-space skip early-out
    //   RED→ORANGE    hard hit (green = normalized hit distance: red=near, orange/yellow=far)
    //   dark GREEN    penumbra-limited shadow (darker = stronger)
    //   WHITE         fully lit
    //   MAGENTA       no SDF light selected (no trace ran)
    if uniforms.sdf_shadow_mode == 3u {
        let depth_dims = vec2<f32>(textureDimensions(sdf_shadow_depth));
        let half_dims = vec2<f32>(textureDimensions(sdf_shadow_factor));
        let h_max = half_dims - vec2<f32>(1.0);
        let half_xy = (in.clip_position.xy / depth_dims) * half_dims;
        let h = vec2<i32>(clamp(floor(half_xy), vec2<f32>(0.0), h_max));
        let code = textureLoad(sdf_shadow_factor, h, 0).rgb;
        return ForwardShaded(vec4<f32>(code, base_color.a), static_diffuse, vec3<f32>(0.0));
    }
    // TEMP DEBUG: SDF shadow path visualization (mode 4). The half-res pass
    // encoded the reconstructed GEOMETRIC NORMAL as RGB = normal*0.5+0.5 (see
    // the debug branch in sdf_shadow.wgsl's `cs_main`). Sample it with a NEAREST
    // half-res tap — NOT the per-light bilateral upsample, which would blend
    // distinct normals into meaningless intermediate colors. Color meaning:
    //   +X→reddish  +Y→greenish  +Z→bluish; flat faces show a smooth constant
    //   color, edges/corners may show seams. Mid-gray (0.5,0.5,0.5) = the
    //   reconstruction was unusable (degenerate / off-screen neighborhood).
    if uniforms.sdf_shadow_mode == 4u {
        let depth_dims = vec2<f32>(textureDimensions(sdf_shadow_depth));
        let half_dims = vec2<f32>(textureDimensions(sdf_shadow_factor));
        let h_max = half_dims - vec2<f32>(1.0);
        let half_xy = (in.clip_position.xy / depth_dims) * half_dims;
        let h = vec2<i32>(clamp(floor(half_xy), vec2<f32>(0.0), h_max));
        let n = textureLoad(sdf_shadow_factor, h, 0).rgb;
        return ForwardShaded(vec4<f32>(n, base_color.a), static_diffuse, vec3<f32>(0.0));
    }
    if uniforms.sdf_shadow_mode == SHADOWMASK_VISUALIZE_MODE {
        return ForwardShaded(vec4<f32>(shadowmask_union, base_color.a), static_diffuse, vec3<f32>(0.0));
    }
    if uniforms.sdf_shadow_mode == SHADOWMASK_RAW_POOL_VISIBILITY_MODE {
        let g = shadowmask_raw_pool_visibility;
        return ForwardShaded(vec4<f32>(g, g, g, base_color.a), static_diffuse, vec3<f32>(0.0));
    }
    return ForwardShaded(vec4<f32>(rgb, base_color.a), static_diffuse, highlight);
}
