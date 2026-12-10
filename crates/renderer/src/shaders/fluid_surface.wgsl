// Fluid surface pass: translucent, two-sided fluid faces moving in whole texels,
// lit by baked SH indirect and baked direct SH per grid vertex and by dynamic
// lights per fragment, and mirroring their room through distance-corrected
// box-projected reflection probes (fluid_reflection.wgsl), with the screen-space
// layer, which the reflection pass resolves first (fluid_reflection_pass.wgsl),
// composited over them. Motion lives in fluid_motion.wgsl.
// See: context/lib/rendering_pipeline.md §7.3a

// --- Group 0: camera uniforms (shared with forward and billboard) ---
// Field offsets mirror the Rust `Uniforms` writer; see billboard.wgsl.
struct Uniforms {
    view_proj: mat4x4<f32>,
    camera_position: vec3<f32>,
    ambient_floor: f32,
    // Dynamic-tier record count: the prefix of `lights`.
    light_count: u32,
    // Level-relative animation clock (`script_time`), seconds.
    time: f32,
    light_term_mask: u32,
    indirect_scale: f32,
    sdf_shadow_flags: u32,
    sdf_shadow_mode: u32,
    sdf_force_visibility_one: u32,
    direct_scale: f32,
    has_scatter: u32,
    // Bit 0: a baked DIRECT SH section is present. Bits 1..31: the raw
    // section-45 AnimatedBakedLights tail count.
    has_direct: u32,
    // Dynamic tier, then the mover-only animated-baked tail, then promoted
    // static. The fluid reads only the dynamic prefix (`light_count`).
    total_light_count: u32,
    _spec_shadowmask_flags_inert: u32,
};
@group(0) @binding(0) var<uniform> uniforms: Uniforms;

// --- Group 1: the face's world material (shared with forward and movers) ---
// Only albedo, emissive, the per-material uniform and the sampler are read.
@group(1) @binding(0) var base_texture: texture_2d<f32>;
@group(1) @binding(1) var emissive_texture: texture_2d<f32>;
struct MaterialUniform {
    shininess: f32,
    emissive_strength: f32,
    // Surface Depth fields; a fluid face never marches.
    surface_depth_peak_raise: f32,
    surface_depth_trough: f32,
    surface_depth_meters: f32,
    surface_depth_fade_distance: f32,
    surface_depth_quantize_levels: f32,
    surface_depth_march: u32,
};
@group(1) @binding(3) var<uniform> material: MaterialUniform;
@group(1) @binding(5) var aniso_sampler: sampler;

// --- Group 2: dynamic lights (shared with forward and billboard) ---
struct GpuLight {
    position_and_type: vec4<f32>,
    color_and_falloff_model: vec4<f32>,
    direction_and_range: vec4<f32>,
    cone_angles_and_pad: vec4<f32>,
};
@group(2) @binding(0) var<storage, read> lights: array<GpuLight>;
@group(2) @binding(1) var<storage, read> light_influence: array<vec4<f32>>;

// --- Group 3: SH irradiance volume (shared with forward and billboard) ---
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
    atlas_tile_rows: u32,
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
// Per animated-baked light compose descriptors, roster-indexed (the loader
// refuses section 54 unless the roster-to-descriptor table is identity). No
// fluid entry reads it; it stays declared for the shared group-3 layout and
// the kept per-fragment oracle (`fluid_reflection_ratio`). The sums pass reads
// the same buffer.
@group(3) @binding(11) var<storage, read> anim_descriptors: array<AnimationDescriptor>;
// Curve samples and per-dynamic-light descriptors, as the forward pass reads
// them, so a scripted light pulses on the water as it does on the walls.
@group(3) @binding(12) var<storage, read> anim_samples: array<f32>;
@group(3) @binding(13) var<storage, read> scripted_light_descriptors: array<AnimationDescriptor>;
@group(3) @binding(14) var sh_depth_moments: texture_3d<u32>;
// Per-direction depth tiles (id 59); a tiled probe's moment G names its tile.
@group(3) @binding(18) var sh_depth_tiles: texture_2d<f32>;
// The promotion-free baked direct SH atlas. Fluid takes baked direct from here per
// vertex (`vs_main`), never from the VERTEX-only billboard scatter volume (binding 17).
@group(3) @binding(15) var sh_direct_atlas: texture_2d_array<f32>;

// --- Group 4: per-volume parameters, one uniform window of draw slots ---
// Mirrors render-cpu `FluidParamsRow`, packed CPU-side. The window rides a
// dynamic offset; the draw's instance index picks the slot inside it.
struct FluidVolumeRow {
    // x = surface opacity, y = fog extinction (3 / fogDistance, 0 = no fog),
    // z = reflectivity (0 for a volume with no probe-bound face), w spare.
    surface: vec4<f32>,
    // rgb = fog albedo (fogColor scaled), w spare.
    fog_albedo: vec4<f32>,
    // x = 1 / wavePeriod, y = amplitude, z = length min, w = length max; all 0 = no wave.
    wave: vec4<f32>,
};
struct FluidVolumeParams {
    slots: array<FluidVolumeRow, 1360>,
};
@group(4) @binding(0) var<uniform> fluid_volumes: FluidVolumeParams;

// The level's water probe pool: one capture tile per slot's array layer,
// sampled at level 0 through the SH atlas's linear-clamp sampler, and the
// share table, one row per slot, written as each slot installs. Mirrors
// render-cpu `fluid_surface::reflection`'s `FluidProbeLightGpu`,
// `FluidProbeGpu` and table header.
struct FluidProbeLight {
    reference: vec3<f32>,
    roster_index: u32,
    // One unorm10x3 RGB share per lobe, red lowest; the tail pads.
    shares: array<vec4<u32>, 2>,
};
struct FluidProbe {
    box_min: vec3<f32>,
    _pad0: u32,
    box_max: vec3<f32>,
    _pad1: u32,
    capture_point: vec3<f32>,
    layer: u32,
    lights: array<FluidProbeLight, 4>,
};
struct FluidProbeTable {
    // The water pool: x = tile dimension, y = tile border, z = slot count,
    // w = the authored colour mip its mip 0 holds (0; water reads no other).
    tile: vec4<u32>,
    // The world-face class's reflection distance; 0 here. Water has no
    // reflection distance and never reads it.
    reach: vec4<f32>,
    // Laid out at the water ceiling (render-cpu `FLUID_PROBE_TABLE_BYTES`, a
    // test pins the literal), indexed by water slot.
    probes: array<FluidProbe, 256>,
};
@group(4) @binding(1) var fluid_probe_array: texture_2d_array<f32>;
@group(4) @binding(2) var<uniform> fluid_probes: FluidProbeTable;
// Beside each capture tile, in the same layer, mapping and border: the mean
// inverse L1 distance from the capture point to what each texel saw, 0 where
// it saw nothing. Sampled at level 0 through the same sampler.
@group(4) @binding(3) var fluid_probe_distance: texture_2d_array<f32>;
// The water pool's live-lighting sums: one RGB sum per lobe per slot,
// slot-major, written this frame by the sums pass before the fluid pass, read
// by fs_main_reflecting. Laid out at the water ceiling; mirrors render-cpu
// `FLUID_PROBE_SUMS_BYTES`.
// IP rule (owner review to change, rendering_pipeline.md §7.3a): only
// probe-bound faces of geometry with fixed position and orientation read the
// sums; a probe bound to a moving surface keeps the per-fragment ratio.
struct FluidProbeSums {
    lobes: array<vec4<f32>, 1536>,
};
@group(4) @binding(4) var<uniform> fluid_probe_sums: FluidProbeSums;
// The water pool's level-id → slot map, read by vs_main alone
// (reflection_probe_slot.wgsl): VERTEX-only storage, as the lightmap block
// table is, so the fragment stage's bindings are unchanged.
@group(4) @binding(5) var<storage, read> reflection_probe_slots: array<ReflectionProbeSlotEntry>;

// --- Group 5: fluid scene inputs, rebuilt with the scene targets and the reflection target ---
// Scene depth, loaded under the pass's read-only depth attachment.
@group(5) @binding(0) var scene_depth: texture_depth_2d;
struct FluidSceneInputs {
    // The frame's eye fog weight.
    fog_weight: f32,
    // The mod's reflection style: FLUID_REFLECTION_STYLE_SMOOTH, else pixel.
    reflection_style: u32,
    // The reflection target's extent over the scene's, per axis; 0 while
    // only its 1x1 placeholder is bound.
    ssr_scale: vec2<f32>,
};
@group(5) @binding(1) var<uniform> fluid_scene: FluidSceneInputs;
// The screen-space reflection layer, premultiplied (c x SSR, c), written this
// frame by the reflection pass, which clears it to c = 0 first. Only
// fs_main_reflecting reads it, so the reflection-free entry declares nothing
// new.
@group(5) @binding(2) var reflection_target: texture_2d<f32>;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    // Second vertex buffer: the face's drift in texture periods per second,
    // rewritten in place whenever drift re-resolves.
    @location(3) drift_rate: vec2<f32>,
    // Third vertex buffer: the face's level probe id, written once at
    // install; FLUID_REFLECTION_NO_PROBE for a face no binding names.
    @location(4) probe: u32,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) world_position: vec3<f32>,
    @location(3) @interpolate(flat) slot: u32,
    // The face's drift scroll this frame, texture periods in [-0.5, 0.5).
    @location(4) @interpolate(flat) drift_scroll: vec2<f32>,
    // The face's probe's water slot, or FLUID_REFLECTION_NO_PROBE: unbound,
    // or not resident, which the fragment reads exactly as unbound.
    @location(5) @interpolate(flat) probe: u32,
    // Ambient floor, SH indirect and baked direct SH at the vertex, masked and
    // scaled (`fluid_baked_light`), interpolated across the face's grid.
    @location(6) baked: vec3<f32>,
    // The face's probe's install fade this frame (reflection_probe_slot.wgsl),
    // one weight for the face's whole reflection stack.
    @location(7) @interpolate(flat) probe_fade: f32,
};

@vertex
fn vs_main(in: VertexInput, @builtin(instance_index) slot: u32) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = uniforms.view_proj * vec4<f32>(in.position, 1.0);
    out.uv = in.uv;
    out.world_normal = in.normal;
    out.world_position = in.position;
    out.slot = slot;
    out.drift_scroll = fluid_drift_scroll(in.drift_rate, uniforms.time);
    out.probe = reflection_probe_slot(in.probe);
    out.probe_fade = reflection_probe_fade(in.probe, uniforms.time);
    out.baked = fluid_baked_light(in.position, in.normal);
    return out;
}

// Depth fog. Mirrors `postretro_render_cpu::fluid_surface::fog`: each fog
// function and constant here is pinned to it, and `fluid_shade`'s tail inlines its
// `fog_fragment`. The extinction constants are CPU-only, used in packing.
const FLUID_FOG_BAND: f32 = 0.08;
const FLUID_FOG_PATH_MAX: f32 = 1.0e4;
const FLUID_FOG_DENOM_EPSILON: f32 = 1.0e-8;
const FLUID_FOG_ALPHA_EPSILON: f32 = 1.0e-4;

// Metres the view ray runs past the fragment to the scene depth behind it.
// The ray is linear in clip space, so solving its NDC depth needs no inverse.
fn fluid_fog_path(view_proj: mat4x4<f32>, camera: vec3<f32>, frag: vec3<f32>, depth: f32) -> f32 {
    let c0 = view_proj * vec4<f32>(camera, 1.0);
    let c1 = view_proj * vec4<f32>(frag, 1.0);
    let denom = (c1.z - c0.z) - depth * (c1.w - c0.w);
    let s = select(FLUID_FOG_PATH_MAX, (depth * c0.w - c0.z) / denom,
        abs(denom) > FLUID_FOG_DENOM_EPSILON);
    return clamp(s - 1.0, 0.0, FLUID_FOG_PATH_MAX) * length(frag - camera);
}

fn fluid_fog_transmittance(extinction: f32, path: f32) -> f32 {
    return exp(-extinction * path);
}

// 0 at and below the face's own plane, 1 one band above it along the
// outward normal, so an eye bobbing at a plane never flips the murk.
fn fluid_fog_proximity(camera: vec3<f32>, frag: vec3<f32>, outward: vec3<f32>) -> f32 {
    return clamp(dot(camera - frag, outward) / FLUID_FOG_BAND, 0.0, 1.0);
}

fn fluid_fog_seen_from_outside(outward: vec3<f32>, view: vec3<f32>) -> bool {
    return dot(outward, view) > 0.0;
}

fn fluid_fog_layer_opacity(weight: f32, proximity: f32, transmittance: f32) -> f32 {
    return weight * proximity * (1.0 - transmittance);
}

// Surface over fog over scene, as one straight-alpha output.
fn fluid_fog_composite(rgb: vec3<f32>, alpha: f32, fog_rgb: vec3<f32>, fog_opacity: f32) -> vec4<f32> {
    let total = 1.0 - (1.0 - alpha) * (1.0 - fog_opacity);
    let out = (rgb * alpha + fog_rgb * ((1.0 - alpha) * fog_opacity))
        / max(total, FLUID_FOG_ALPHA_EPSILON);
    return vec4<f32>(out, total);
}

// Post Retro sample, the same body as kinematic_brush.wgsl (pinned by a parity
// test), reconstructing through the shared `post_retro_texel_uv`
// (`material_shading.wgsl`). The seam width and mip footprint come from the
// UNWARPED derivatives: the warp shifts the sample point, it does not change
// the pixel footprint.
fn sample_post_retro(tex: texture_2d<f32>, samp: sampler, uv: vec2<f32>,
                     ddx: vec2<f32>, ddy: vec2<f32>) -> vec4<f32> {
    let dims = vec2<f32>(textureDimensions(tex, 0));
    let uv_recon = post_retro_texel_uv(uv, dims, ddx, ddy);
    return textureSampleGrad(tex, samp, uv_recon, ddx, ddy);
}

fn has_direct_sh() -> bool {
    return (uniforms.has_direct & 1u) != 0u;
}

// Indirect (`.a`) and, when baked direct SH exists, direct (`.b`) through one
// shared corner blend. The lookup lifts off the surface along the viewer-side
// normal, and backface rejection is on, as for static world faces.
fn fluid_sample_sh(world_pos: vec3<f32>, n: vec3<f32>, want_direct: bool) -> ShDirPair {
    var result: ShDirPair;
    result.a = vec3<f32>(0.0);
    result.b = vec3<f32>(0.0);
    if sh_grid.has_sh_volume == 0u {
        return result;
    }
    const SH_NORMAL_OFFSET_M: f32 = 0.1;
    let offset_world = world_pos + n * SH_NORMAL_OFFSET_M * sh_grid.cell_size;
    let gdims_f = max(vec3<f32>(sh_grid.grid_dimensions) - vec3<f32>(1.0), vec3<f32>(0.0));
    let cell_coord = (offset_world - sh_grid.grid_origin) /
        max(sh_grid.cell_size, vec3<f32>(1.0e-6));
    let gf = clamp(cell_coord, vec3<f32>(0.0), gdims_f);
    let gi = vec3<u32>(floor(gf));
    let gfrac = fract(gf);
    let probe_occlusion = sh_grid.probe_occlusion != 0u;
    if want_direct {
        return sample_sh_indirect_direct_corners(
            sh_direct_atlas, gi, gfrac, offset_world, n, n, SH_BACKFACE_HARD, probe_occlusion,
        );
    }
    result.a = sample_sh_indirect_corners_depth_aware(
        gi, gfrac, offset_world, n, n, SH_BACKFACE_HARD, probe_occlusion,
    );
    return result;
}

// The baked terms at one grid vertex: ambient floor, SH indirect and baked
// direct SH under the frame's mask and scales. The field varies at probe
// spacing and the grid cuts every face at sub-probe spacing, so evaluating it
// per vertex and interpolating buys what per fragment did, at a fraction of
// the cost. The lookup lifts along the viewer-side normal, as the fragment's
// runtime lights shade: for a planar face every vertex takes the same side.
// Static/animated isolation happens in the compose passes. Binding 15 here is
// the promotion-free direct atlas: every baked light at full weight whatever
// promotion does, so promotion never changes a fluid.
fn fluid_baked_light(world_pos: vec3<f32>, outward: vec3<f32>) -> vec3<f32> {
    var n = normalize(outward);
    if dot(n, uniforms.camera_position - world_pos) < 0.0 {
        n = -n;
    }
    const LIGHT_TERM_AMBIENT_FLOOR: u32 = 0x01u;
    const LIGHT_TERM_INDIRECT_STATIC: u32 = 0x02u;
    const LIGHT_TERM_INDIRECT_ANIMATED: u32 = 0x04u;
    let light_terms = uniforms.light_term_mask;
    let use_ambient_floor = (light_terms & LIGHT_TERM_AMBIENT_FLOOR) != 0u;
    let use_indirect = (light_terms & (LIGHT_TERM_INDIRECT_STATIC | LIGHT_TERM_INDIRECT_ANIMATED)) != 0u;
    let sh = fluid_sample_sh(world_pos, n, has_direct_sh());
    var lighting = select(vec3<f32>(0.0), vec3<f32>(uniforms.ambient_floor), use_ambient_floor);
    if use_indirect {
        lighting = lighting + sh.a * uniforms.indirect_scale;
    }
    return lighting + sh.b * uniforms.direct_scale;
}

// One dynamic-prefix runtime light's diffuse contribution, unshadowed.
fn fluid_light(light_idx: u32, world_pos: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let influence = light_influence[light_idx];
    let inf_radius = influence.w;
    if inf_radius <= 1.0e30 {
        let d = world_pos - influence.xyz;
        if dot(d, d) > inf_radius * inf_radius {
            return vec3<f32>(0.0);
        }
    }

    let light = lights[light_idx];
    let light_type = bitcast<u32>(light.position_and_type.w);
    let falloff_model = bitcast<u32>(light.color_and_falloff_model.w);
    var effective_color = light.color_and_falloff_model.xyz;
    var effective_aim = light.direction_and_range.xyz;
    let desc = scripted_light_descriptors[light_idx];
    if desc.is_active != 0u {
        let cycle_t = animation_curve_t(desc.period, desc.phase, uniforms.time);
        if desc.color_count > 0u {
            let unit_sample = max(
                sample_color_catmull_rom(desc.color_offset, desc.color_count, cycle_t, desc.base_color),
                vec3<f32>(0.0),
            );
            let intensity = light_eval_scripted_intensity_scalar(light.color_and_falloff_model.xyz, desc.base_color);
            let brightness = max(sample_curve_catmull_rom(desc.brightness_offset, desc.brightness_count, cycle_t), 0.0);
            effective_color = unit_sample * intensity * brightness;
        } else if desc.brightness_count > 0u {
            let brightness = max(sample_curve_catmull_rom(desc.brightness_offset, desc.brightness_count, cycle_t), 0.0);
            effective_color = light.color_and_falloff_model.xyz * brightness;
        }
        if light_type == 1u && desc.direction_count > 0u {
            effective_aim = light_eval_animated_direction(desc, cycle_t, effective_aim);
        }
    } else if light_eval_scripted_descriptor_present(desc) {
        effective_color = vec3<f32>(0.0);
    }

    var L: vec3<f32>;
    var attenuation: f32;
    switch light_type {
        case 0u: {
            let to_light = light.position_and_type.xyz - world_pos;
            let dist = length(to_light);
            L = to_light / max(dist, 0.0001);
            attenuation = light_eval_falloff(dist, light.direction_and_range.w, falloff_model);
        }
        case 1u: {
            let to_light = light.position_and_type.xyz - world_pos;
            let dist = length(to_light);
            L = to_light / max(dist, 0.0001);
            attenuation = light_eval_falloff(dist, light.direction_and_range.w, falloff_model)
                * light_eval_cone_attenuation(L, effective_aim, light.cone_angles_and_pad.x, light.cone_angles_and_pad.y);
        }
        default: {
            L = -effective_aim;
            attenuation = 1.0;
        }
    }
    return effective_color * attenuation * max(dot(n, L), 0.0);
}

// What the reflection tail needs from the shared shading. Only
// `fs_main_reflecting` reads past `surface`.
struct FluidShaded {
    surface: vec4<f32>,
    outward: vec3<f32>,
    view_dir: vec3<f32>,
    uv_dx_texels: vec2<f32>,
    uv_dy_texels: vec2<f32>,
    dims: vec2<f32>,
    texels_per_pixel: f32,
    reflectivity: f32,
};

// Everything up to and including the fog composite. Both fragment entry
// points share it, so they match pixel for pixel wherever the reflecting
// gate is shut.
fn fluid_shade(in: VertexOutput) -> FluidShaded {
    // Derivatives in uniform control flow, from the unwarped UV.
    let ddx = dpdx(in.uv);
    let ddy = dpdy(in.uv);
    let dims = vec2<f32>(textureDimensions(base_texture, 0));
    let texels_per_pixel = max(length(ddx * dims), length(ddy * dims));
    let row = fluid_volumes.slots[in.slot];
    let uv = fluid_warp_uv(in.uv, in.drift_scroll, dims, row.wave, uniforms.time, texels_per_pixel);
    let albedo = sample_post_retro(base_texture, aniso_sampler, uv, ddx, ddy);

    // Two-sided: shade the side the camera sees. For a planar face this is
    // exactly the back-face test, and it holds whatever the winding. Fog reads
    // the outward normal, never this viewer-flipped one.
    let V = normalize(uniforms.camera_position - in.world_position);
    let outward = normalize(in.world_normal);
    var n = outward;
    if dot(n, V) < 0.0 {
        n = -n;
    }

    const LIGHT_TERM_DYNAMIC_DIRECT: u32 = 0x20u;
    let use_dynamic = (uniforms.light_term_mask & LIGHT_TERM_DYNAMIC_DIRECT) != 0u;

    // Baked terms arrive per vertex, interpolated across the grid.
    var lighting = in.baked;

    // Runtime lights: the dynamic prefix only. Promoted static and animated
    // lights reach the fluid through the promotion-free baked direct term,
    // which keeps their static occlusion; adding their unshadowed runtime
    // records too would count them twice and light through walls.
    if use_dynamic {
        for (var i: u32 = 0u; i < uniforms.light_count; i = i + 1u) {
            lighting = lighting + fluid_light(i, in.world_position, n);
        }
    }

    var rgb = albedo.rgb * lighting;
    if material.emissive_strength > 0.0 {
        rgb = rgb + sample_post_retro(emissive_texture, aniso_sampler, uv, ddx, ddy).rgb
            * material.emissive_strength;
    }
    let opacity = clamp(row.surface.x, 0.0, 1.0);
    let alpha = albedo.a * opacity;
    // Seen from outside a fogged fluid, the scene behind the face lies under
    // it: composite surface over fog over scene in one output. Clear fluids
    // and faces seen from inside keep exactly the surface.
    var surface = vec4<f32>(rgb, alpha);
    let extinction = row.surface.y;
    if extinction > 0.0 && fluid_fog_seen_from_outside(outward, V) {
        let depth = textureLoad(scene_depth, vec2<i32>(in.clip_position.xy), 0);
        let path = fluid_fog_path(uniforms.view_proj, uniforms.camera_position, in.world_position,
            depth);
        let transmittance = fluid_fog_transmittance(extinction, path);
        let proximity = fluid_fog_proximity(uniforms.camera_position, in.world_position, outward);
        let fog_opacity = fluid_fog_layer_opacity(fluid_scene.fog_weight, proximity, transmittance);
        surface = fluid_fog_composite(rgb, alpha, row.fog_albedo.rgb * lighting, fog_opacity);
    }
    return FluidShaded(surface, outward, V, ddx * dims, ddy * dims, dims, texels_per_pixel,
        row.surface.z);
}

// Reflection-free entry: the shading alone. It is its own entry point, not an
// override branch, so naga leaves the reflection globals out of its signature.
@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return fluid_shade(in).surface;
}

// The screen-space layer this fragment composites. Smooth reads the target
// bilinearly at its own screen position; pixel reads it nearest at its water
// texel cell's centre projected to the screen, so a reduced target never lays
// a screen-aligned grid over the cell's block, and a centre off screen reads
// c = 0. Level-0 reads only: this runs past the reflecting gate.
fn fluid_reflection_screen_layer(style: u32, frag_xy: vec2<f32>, texel_uv: vec2<f32>,
                                 world_position: vec3<f32>, axes: FluidTexelAxes) -> vec4<f32> {
    let extent = vec2<f32>(textureDimensions(scene_depth));
    if style == FLUID_REFLECTION_STYLE_SMOOTH {
        return textureSampleLevel(reflection_target, sh_atlas_sampler, frag_xy / extent, 0.0);
    }
    let centre = fluid_reflection_cell_centre(texel_uv, world_position, axes);
    let clip = uniforms.view_proj * vec4<f32>(centre, 1.0);
    if !(clip.w > 0.0) {
        return vec4<f32>(0.0);
    }
    let ndc = clip.xy / clip.w;
    let pixel = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * extent;
    if any(pixel < vec2<f32>(0.0)) || any(pixel >= extent) {
        return vec4<f32>(0.0);
    }
    let last = textureDimensions(reflection_target) - vec2<u32>(1u);
    return textureLoad(reflection_target, min(vec2<u32>(pixel * fluid_scene.ssr_scale), last), 0);
}

@fragment
fn fs_main_reflecting(in: VertexOutput) -> @location(0) vec4<f32> {
    // The world position's derivatives, for the pixel reflection style's
    // texel axes, in uniform control flow before the first branch.
    let ddx_world = dpdx(in.world_position);
    let ddy_world = dpdy(in.world_position);
    let shaded = fluid_shade(in);
    let surface = shaded.surface;
    let outward = shaded.outward;
    let V = shaded.view_dir;
    let dims = shaded.dims;
    let texels_per_pixel = shaded.texels_per_pixel;
    // A probe-bound face seen from above under the all-terms mask mirrors its
    // probe, with the screen-space layer over it, at union coverage; every
    // other fragment is unchanged. The reflection starts from the style's
    // point and sees the eye from there. A probe installing in play fades the
    // whole stack in by its install fade, which multiplies F: probe term,
    // screen-space layer and planar fill alike. At weight 0, the install
    // frame, the face keeps its surface exactly as an unbound face does.
    // IP rule (owner review to change, rendering_pipeline.md §7.3a): the fade
    // reads the install time and the scene clock alone and never scales a
    // tile, share, sum or s.
    let reflectivity = shaded.reflectivity;
    if !fluid_reflection_gate(in.probe, outward, V, uniforms.light_term_mask, reflectivity)
        || in.probe_fade <= 0.0 {
        return surface;
    }
    let axes = fluid_reflection_texel_axes(shaded.uv_dx_texels, shaded.uv_dy_texels, ddx_world, ddy_world);
    // One style for both layers: the probe's cell point and the target read.
    let style = fluid_scene.reflection_style;
    let point = fluid_reflection_point(style, in.uv * dims, in.world_position,
        outward, axes, uniforms.time, texels_per_pixel, fluid_probes.probes[in.probe].box_min,
        fluid_probes.probes[in.probe].box_max, fluid_probes.probes[in.probe].capture_point);
    let view = normalize(uniforms.camera_position - point.position);
    // IP rule (owner review to change, rendering_pipeline.md §7.3a): the probe
    // lookup is keyed to its own search from this fragment or cell point, never
    // to the screen-space hit, its depth or its screen position.
    let reflection = fluid_reflection_sample(in.probe, point.position, view, point.normal);
    // From above, an eye within the fog's band of the plane scales the term
    // by its height through the band, the fog's own proximity, reaching 0 at
    // the plane: an eye bobbing there never flips the mirror. F is unshadowed;
    // the capture shadow scales the probe's share alone.
    let band = fluid_fog_proximity(uniforms.camera_position, in.world_position, outward);
    let fresnel = fluid_reflection_fresnel(dot(view, outward), reflectivity) * band * in.probe_fade;
    let screen = fluid_reflection_screen_layer(style, in.clip_position.xy, in.uv * dims,
        in.world_position, axes);
    return fluid_reflection_layered_composite(surface, reflection.capture, reflection.weight, screen,
        fresnel);
}
