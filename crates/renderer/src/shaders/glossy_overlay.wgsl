// The glossy world overlay: an Equal-depth redraw of glossy buckets adding W x (R - D_static) over forward's colour; mirrors render-cpu `glossy_reflection` and `reflection_probe_mips`.
// See: context/lib/rendering_pipeline.md §7.3a (Glossy world faces)

// R is the bound probe's reflection coloured as the texel's highlight, W its
// Fresnel x `_s` x sharpness fade x the stack's install and reflection-distance
// fades x capture-shadow weight, and D_static forward's static diffuse at the
// same pixel. On up-facing faces at the tiers that run the floor layer, the
// `_floor` entries composite the floor layer's (c x X, c) over the probe term
// in water's layered form. Concatenated with
// glossy_surface.wgsl (the camera and world-material groups and the world
// vertex), glossy_overlay_shading.wgsl (where the fragment reflects from and
// about which normal), material_shading.wgsl (the tint rule),
// surface_depth.wgsl (forward's march), reflection_probe_blur.wgsl (the
// exponent -> mip function), reflection_probe_lobes.wgsl, fluid_motion.wgsl,
// fluid_reflection_ray.wgsl and fluid_reflection.wgsl, whose hemisphere, box
// hit and Fresnel it reuses by name, and fluid_reflection_about.wgsl (the
// search, lookup and live lighting about the face's hemisphere axis).

// --- Group 2: the level's world probe pool, read only: its colour array
// (four slots per layer, a 2x2 grid at every mip), share table and distance
// array, the live-lighting sums the sums pass wrote this frame, all indexed by
// world slot, and its level-id -> slot map, which vs_main alone reads. The
// fluid shader's structs member for member; the table and sums are storage
// sized to the pool.
struct FluidProbeLight {
    reference: vec3<f32>,
    roster_index: u32,
    shares: array<vec4<u32>, 2>,
};
struct FluidProbe {
    box_min: vec3<f32>,
    _pad0: u32,
    box_max: vec3<f32>,
    _pad1: u32,
    capture_point: vec3<f32>,
    slot: u32,
    lights: array<FluidProbeLight, 4>,
};
struct FluidProbeTable {
    // x = the pool's tile dimension (one slot's tile, not the layer), y = tile
    // border, z = slot count, w = the authored colour mip the pool's mip 0
    // holds.
    tile: vec4<u32>,
    // x = the section's reflection distance, metres, y = where its fade
    // begins: a glossy fragment's whole stack fades to 0 across them.
    reach: vec4<f32>,
    probes: array<FluidProbe>,
};
// IP rule (owner review to change, rendering_pipeline.md §7.3a): only
// probe-bound faces of geometry with fixed position and orientation read the
// sums; glossy buckets are static world faces.
struct FluidProbeSums {
    lobes: array<vec4<f32>>,
};
@group(2) @binding(0) var fluid_probe_array: texture_2d_array<f32>;
@group(2) @binding(1) var<storage, read> fluid_probes: FluidProbeTable;
@group(2) @binding(2) var fluid_probe_distance: texture_2d_array<f32>;
@group(2) @binding(3) var<storage, read> fluid_probe_sums: FluidProbeSums;
@group(2) @binding(4) var<storage, read> reflection_probe_slots: array<ReflectionProbeSlotEntry>;

// --- Group 3: the frame's inputs: forward's static diffuse, read at the
// fragment's own pixel, and the linear-clamp sampler the probe reads take
// (named as the fluid shader names the one it borrows). D_static's alpha is
// the coplanar-mover guard's mark: 0 as forward clears and writes it, 1 where
// this frame's mover guard pass found a mover. Binding 2 is the floor layer's
// target, premultiplied (c x X, c) at the floor tier's fraction of the scene:
// read by the `_floor` entries alone, so every other entry declares nothing
// new; a 1x1 placeholder of c = 0 where no floor layer runs.
@group(3) @binding(0) var static_diffuse: texture_2d<f32>;
@group(3) @binding(1) var sh_atlas_sampler: sampler;
@group(3) @binding(2) var floor_layer: texture_2d<f32>;

// Water's reflectance scale (0.02 x surfaceReflectivity): an untinted texel's
// head-on base of 0.04, raised by its tint to water's mirror cap, 1.
const GLOSSY_REFLECTIVITY_UNTINTED: f32 = 2.0;
const GLOSSY_REFLECTIVITY_FULL_TINT: f32 = 50.0;
// The sharpness fade: no weight at or below the floor exponent, full weight
// at or above the full-weight exponent, linear in log2 of the exponent between.
const GLOSSY_SHARPNESS_FLOOR_EXPONENT: f32 = 8.0;
const GLOSSY_FULL_WEIGHT_EXPONENT: f32 = 16.0;

// sh_sample.wgsl's `oct_encode_unquantized`, statement for statement: the
// probe tiles' octahedral mapping, which fluid_reflection.wgsl reads through.
fn oct_encode_unquantized(dir_in: vec3<f32>) -> vec2<f32> {
    let dir = normalize(dir_in);
    var p = dir.xy / max(abs(dir.x) + abs(dir.y) + abs(dir.z), 1.0e-6);
    if (dir.z < 0.0) {
        let old = p;
        p = vec2<f32>(
            (1.0 - abs(old.y)) * select(-1.0, 1.0, old.x >= 0.0),
            (1.0 - abs(old.x)) * select(-1.0, 1.0, old.y >= 0.0),
        );
    }
    return p * 0.5 + vec2<f32>(0.5);
}

@vertex
fn vs_main(in: GlossyVertexInput) -> GlossyVertexOutput {
    var out: GlossyVertexOutput;
    out.clip_position = uniforms.view_proj * vec4<f32>(in.position, 1.0);
    out.world_position = in.position;
    out.world_normal = oct_decode(in.normal_oct);
    out.probe = reflection_probe_slot(in.probe);
    out.probe_fade = reflection_probe_fade(in.probe, uniforms.time);
    out.uv = in.base_uv;
    // forward.wgsl's tangent decode, statement for statement.
    let sign_bit = in.tangent_packed.y & 0x8000u;
    let v_15bit = in.tangent_packed.y & 0x7FFFu;
    let v_16bit = v_15bit * 65535u / 32767u;
    out.world_tangent = oct_decode(vec2<u32>(in.tangent_packed.x, v_16bit));
    out.bitangent_sign = select(-1.0, 1.0, sign_bit != 0u);
    return out;
}

// The sharpness fade. Mirrors level-format `glossy_sharpness_fade`.
fn glossy_sharpness_fade(exponent: f32) -> f32 {
    let floor = log2(GLOSSY_SHARPNESS_FLOOR_EXPONENT);
    let full = log2(GLOSSY_FULL_WEIGHT_EXPONENT);
    return clamp((log2(exponent) - floor) / (full - floor), 0.0, 1.0);
}

// What one read of a texel's material says about its reflection: `_s` x the
// sharpness fade, water's reflectivity raised by the tint, and the colour the
// texel's highlight takes (the tint rule's for a tinted texel, raw albedo
// without `_t`), and the exponent its highlight shades at, which picks the
// colour mips R reads. A texel without smoothness shades at the minimum
// exponent, below the floor, so it reflects nothing. Mirrors render-cpu
// `glossy_texel`.
struct GlossyTexel {
    mask: f32,
    reflectivity: f32,
    colour: vec3<f32>,
    exponent: f32,
};

fn glossy_texel(slot: vec4<f32>, albedo: vec3<f32>) -> GlossyTexel {
    let texel = specular_texel(slot, SPECULAR_EXPONENT_MIN);
    return GlossyTexel(
        texel.intensity * glossy_sharpness_fade(texel.exponent),
        select(GLOSSY_REFLECTIVITY_UNTINTED,
            mix(GLOSSY_REFLECTIVITY_UNTINTED, GLOSSY_REFLECTIVITY_FULL_TINT, texel.tint),
            texel.tinted),
        select(albedo, specular_tint(albedo, texel.tint), texel.tinted),
        texel.exponent,
    );
}

// F, the texel's unshadowed weight: water's Schlick Fresnel at the texel's
// reflectivity, times its mask. Mirrors render-cpu `glossy_fresnel`.
fn glossy_fresnel(texel: GlossyTexel, cos_theta: f32) -> f32 {
    return fluid_reflection_fresnel(cos_theta, texel.reflectivity) * texel.mask;
}

// The signed addition over forward's colour: F x colour x [c x X + (1 - c) x
// s x R] - W x D_static at W = F x [c + (1 - c) x s], capped at 1, so the
// output is forward + W x (R - D_static), R coloured as the highlight. `screen`
// is the floor layer's premultiplied (c x X, c); zero (the probe term alone)
// where no screen-space layer runs. s = 0 at c = 0 adds exactly nothing: the
// capture shadow is withheld, never filled. Mirrors render-cpu
// `glossy_composite`. IP rule (owner review to change, rendering_pipeline.md
// §7.3a): s scales the probe's share alone, so F x colour x c x X is the
// same at every s.
fn glossy_composite(static_diffuse: vec3<f32>, probe: vec3<f32>, shadow: f32,
                    screen: vec4<f32>, fresnel: f32, colour: vec3<f32>) -> vec3<f32> {
    let confidence = screen.a;
    let probe_share = (1.0 - confidence) * shadow;
    let reflected = colour * (fresnel * (screen.rgb + probe * probe_share));
    let weight = min(fresnel * (confidence + probe_share), 1.0);
    return reflected - static_diffuse * weight;
}

// The narrowest fade band the reflection distance divides by. Mirrors
// render-cpu `GLOSSY_REFLECTION_BAND_EPSILON`.
const GLOSSY_REFLECTION_BAND_EPSILON: f32 = 1.0e-6;

// The reflection distance's weight at a fragment `camera_distance` metres
// from the camera, `reach` the world table's (distance, fade start): 1 up to
// the fade start, a smoothstep down to exactly 0 at the distance, 0 past it.
// Mirrors render-cpu `glossy_reflection_distance_fade`. IP rule (owner review
// to change, rendering_pipeline.md §7.3a): it reads the camera-to-fragment
// distance alone, no view or ray direction, Fresnel, s, distance tile or
// probe colour, and it weights the stack, never choosing a technique.
fn glossy_reflection_distance_fade(camera_distance: f32, reach: vec4<f32>) -> f32 {
    let t = clamp((camera_distance - reach.y) / max(reach.x - reach.y,
        GLOSSY_REFLECTION_BAND_EPSILON), 0.0, 1.0);
    return 1.0 - t * t * (3.0 - 2.0 * t);
}

// The weight on this fragment's whole reflection stack, the probe term and
// the floor layer together: its probe's install fade times the reflection
// distance's fade. It multiplies F, so neither layer pops in on an install or
// crosses the distance alone. Mirrors render-cpu `glossy_stack_weight`.
fn glossy_overlay_stack(in: GlossyVertexOutput) -> f32 {
    return in.probe_fade * glossy_reflection_distance_fade(
        distance(uniforms.camera_position, in.world_position), fluid_probes.reach);
}

// The texel's material at this fragment, read as forward reads it: albedo and
// the specular slot through the Post Retro reconstruction at the UV forward
// shades (its march's, under Surface Depth). `ddx` and `ddy` come from uniform
// control flow.
fn glossy_overlay_texel(uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>) -> GlossyTexel {
    let albedo = sample_post_retro(base_texture, aniso_sampler, uv, ddx, ddy).rgb;
    let slot = sample_post_retro(spec_texture, aniso_sampler, uv, ddx, ddy);
    return glossy_texel(slot, albedo);
}

// The probe term before the material's weight: the bound probe's live-lit
// capture and its capture-shadow weight s. s is 0, and nothing is added, for
// an unbound face, a face seen from behind, or a mask with an all-terms bit
// off (the capture bakes every term together). The hemisphere is the face's
// own, from its flat normal: up-facing faces read above the horizon as water
// does, walls, ceilings and slopes about their normal.
// IP rule (owner review to change, rendering_pipeline.md §7.3a): the probe
// comes from the face's binding alone, by position; the slot derives from
// it inside `glossy_overlay_sample`, and no lookup-direction value picks a
// probe or its hemisphere. No history, no precomputed intersection, and no
// tile is written.
fn glossy_overlay_probe(in: GlossyVertexOutput, surface: GlossySurface,
                        exponent: f32) -> FluidReflectionSample {
    if in.probe == FLUID_REFLECTION_NO_PROBE
        || !fluid_reflection_seen_from_above(surface.outward, surface.view)
        || !fluid_reflection_mask_on(uniforms.light_term_mask) {
        return FluidReflectionSample(vec3<f32>(0.0), 0.0);
    }
    return glossy_overlay_sample(in.probe, surface.origin, surface.view, surface.normal,
        fluid_reflection_hemisphere_axis(surface.outward), exponent);
}

// Water's `fluid_reflection_sample` with the ray kept in the face's
// hemisphere and the colour tap blurred by the texel's exponent: the search
// runs first and ends; only its lookup and weight reach the colour mips and
// the sums blend. The slot comes from the face's probe index alone; the array
// layer and 2x2 quarter come from the slot. Mirrors render-cpu
// `glossy_probe_term`.
fn glossy_overlay_sample(probe: u32, origin: vec3<f32>, view: vec3<f32>, normal: vec3<f32>,
                         axis: vec3<f32>, exponent: f32) -> FluidReflectionSample {
    let ray = fluid_reflection_above_hemisphere(fluid_reflection_mirror(view, normal), axis);
    let slot = fluid_probes.probes[probe].slot;
    let search = fluid_reflection_search_about(origin, ray, fluid_probes.probes[probe].box_min,
        fluid_probes.probes[probe].box_max, fluid_probes.probes[probe].capture_point, axis,
        fluid_probes.tile.xy, slot);
    let capture = glossy_overlay_probe_colour(search.lookup, slot, exponent);
    return FluidReflectionSample(capture * fluid_reflection_ratio_from_sums(probe, search.lookup),
        search.weight);
}

// The probe colour toward `direction` blurred by `exponent`: the two colour
// mips the exponent -> mip function falls between, each read at its own
// tile's UV (interiors do not nest, so one UV cannot address two mips),
// blended. The section's own shape sets the selection: the class's chain is
// the authored chain from mip `first` down, so the function runs against the
// authored mip 0's alpha_0 (the class tile dimension doubled `first` times)
// over the authored chain's length (the installed array's plus `first`), and
// its mip reads `first` levels lower. Mirrors render-cpu
// `reflection_probe_mip_colour`. IP rule (owner review to change,
// rendering_pipeline.md §7.3a): the mips were prefiltered at compile time and
// are only sampled here; the exponent picks a mip, never a probe, and the blur
// reads no capture-shadow weight or distance tile.
fn glossy_overlay_probe_colour(direction: vec3<f32>, slot: u32, exponent: f32) -> vec3<f32> {
    let count = textureNumLevels(fluid_probe_array);
    let first = fluid_probes.tile.w;
    let mip = reflection_probe_exponent_mip(exponent,
        reflection_probe_mip0_texel_angle(fluid_probes.tile.x << first), count + first)
        - f32(first);
    let lower = u32(mip);
    let upper = min(lower + 1u, count - 1u);
    return mix(glossy_overlay_probe_mip(direction, slot, lower),
        glossy_overlay_probe_mip(direction, slot, upper), mip - f32(lower));
}

// Colour mip `mip` toward `direction`, at that mip's own tile UV, placed in
// the slot's quarter of its layer, and level.
fn glossy_overlay_probe_mip(direction: vec3<f32>, slot: u32, mip: u32) -> vec3<f32> {
    let edge = fluid_probes.tile.x >> mip;
    let uv = glossy_probe_slot_uv(fluid_reflection_tile_uv(direction, edge, fluid_probes.tile.y),
        edge, slot);
    return textureSampleLevel(fluid_probe_array, sh_atlas_sampler, uv,
        glossy_probe_slot_layer(slot), f32(mip)).rgb;
}

// World slots per array layer: a 2x2 grid, places in slot order, row-major.
const GLOSSY_PROBE_SLOTS_PER_LAYER: u32 = 4u;
// Subdivisions per texel a world tap's tile-local position snaps to, so the
// snapped position plus the slot's whole-texel origin is exact and a tile
// reads the same texels and weights at every slot. Mirrors render-cpu
// `reflection_probe_pool::PROBE_TAP_SNAP`.
const GLOSSY_PROBE_TAP_SNAP: f32 = 256.0;

// The array layer holding world `slot`'s tiles. Mirrors render-cpu
// `world_slot_layer`.
fn glossy_probe_slot_layer(slot: u32) -> u32 {
    return slot / GLOSSY_PROBE_SLOTS_PER_LAYER;
}

// World `slot`'s layer UV for tile UV `uv` at a mip whose tile edge is
// `edge`: the tile-local texel snapped to 1/256 (round half up), moved by the
// slot's whole-texel origin, over the layer's edge. A tile UV inside the
// tile's bordered rect keeps every bilinear tap inside the slot's own
// quarter, whichever probes fill the other three. Mirrors render-cpu
// `world_slot_uv`.
fn glossy_probe_slot_uv(uv: vec2<f32>, edge: u32, slot: u32) -> vec2<f32> {
    let place = slot % GLOSSY_PROBE_SLOTS_PER_LAYER;
    let origin = vec2<f32>(f32(place % 2u), f32(place / 2u)) * f32(edge);
    let texel = floor(uv * f32(edge) * GLOSSY_PROBE_TAP_SNAP + vec2<f32>(0.5))
        / GLOSSY_PROBE_TAP_SNAP;
    return (texel + origin) / f32(2u * edge);
}

// World slot `slot`'s stored inverse distance at tile UV `uv`, level 0 of a
// tile `edge` texels wide: the search's tap, placed as the colour's is.
fn glossy_probe_distance(uv: vec2<f32>, edge: u32, slot: u32) -> f32 {
    return textureSampleLevel(fluid_probe_distance, sh_atlas_sampler,
        glossy_probe_slot_uv(uv, edge, slot), glossy_probe_slot_layer(slot), 0.0).r;
}

// Forward's D_static at this fragment's own pixel, and in its alpha the
// coplanar-mover guard's mark, in one load.
fn glossy_overlay_static_diffuse(frag_xy: vec2<f32>) -> vec4<f32> {
    return textureLoad(static_diffuse, vec2<u32>(frag_xy), 0);
}

// Whether this frame's mover guard marked this fragment's own pixel: a mover
// shaded it, so the mover pass's output stands there. Only a mover face
// coplanar with the glossy face reaches here; one in front fails Equal.
fn glossy_overlay_mover_covered(d_static: vec4<f32>) -> bool {
    return d_static.a > 0.5;
}

// The overlay's addition at this fragment for a texel of nonzero weight:
// Fresnel from the surface's view against the flat face normal, as water's,
// so a pixel-style texel is one uniform block. A pixel this frame's movers
// cover adds nothing; its mark is read with D_static, in the same load, after
// the search, which holds fewer registers than an early read on the RDNA Mac
// target and adds only work no pixel keeps (a covered pixel is rare: a mover
// face coplanar with the glossy face).
fn glossy_overlay_delta(in: GlossyVertexOutput, texel: GlossyTexel,
                        surface: GlossySurface, stack: f32) -> vec3<f32> {
    let fresnel = glossy_fresnel(texel, dot(surface.view, surface.outward)) * stack;
    let probe = glossy_overlay_probe(in, surface, texel.exponent);
    let d_static = glossy_overlay_static_diffuse(in.clip_position.xy);
    if glossy_overlay_mover_covered(d_static) {
        return vec3<f32>(0.0);
    }
    return glossy_composite(d_static.rgb, probe.capture, probe.weight, vec4<f32>(0.0), fresnel,
        texel.colour);
}

// The floor layer's (c x X, c) this fragment composites, on an up-facing face
// by water's test under the probe term's gate (a bound probe, the face seen
// from its up side, the all-terms mask), else (0, 0). Smooth samples the
// target bilinearly at the fragment's own screen position; pixel loads it
// nearest at the texel centre's projection, so every fragment of a texel
// reads one value, and a centre off screen or behind the camera reads c = 0.
// IP rule (owner review to change, rendering_pipeline.md §7.3a IP rules): no
// normal- or noise-driven offset moves either read.
fn glossy_overlay_floor_screen(in: GlossyVertexOutput, surface: GlossySurface,
                               pixel: bool) -> vec4<f32> {
    if in.probe == FLUID_REFLECTION_NO_PROBE
        || surface.outward.y < REFLECTION_UP_FACING_MIN_COS
        || !fluid_reflection_seen_from_above(surface.outward, surface.view)
        || !fluid_reflection_mask_on(uniforms.light_term_mask) {
        return vec4<f32>(0.0);
    }
    let extent = vec2<f32>(textureDimensions(static_diffuse));
    if !pixel {
        return textureSampleLevel(floor_layer, sh_atlas_sampler, in.clip_position.xy / extent,
            0.0);
    }
    let clip = uniforms.view_proj * vec4<f32>(surface.origin, 1.0);
    if !(clip.w > 0.0) {
        return vec4<f32>(0.0);
    }
    let ndc = clip.xy / clip.w;
    let at = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * extent;
    if any(at < vec2<f32>(0.0)) || any(at >= extent) {
        return vec4<f32>(0.0);
    }
    let size = textureDimensions(floor_layer);
    return textureLoad(floor_layer,
        min(vec2<u32>(at * vec2<f32>(size) / extent), size - vec2<u32>(1u)), 0);
}

// `glossy_overlay_delta` with the floor layer in its composite: water's
// layered form, F = Fresnel x `_s` x sharpness fade, the probe term taking
// the (1 - c) the floor layer leaves. Read after the mover guard's mark, so a
// pixel this frame's movers cover takes nothing from either layer; at c = 0
// it is the probe term's line exactly.
fn glossy_overlay_floor_delta(in: GlossyVertexOutput, texel: GlossyTexel,
                              surface: GlossySurface, pixel: bool, stack: f32) -> vec3<f32> {
    let fresnel = glossy_fresnel(texel, dot(surface.view, surface.outward)) * stack;
    let probe = glossy_overlay_probe(in, surface, texel.exponent);
    let d_static = glossy_overlay_static_diffuse(in.clip_position.xy);
    if glossy_overlay_mover_covered(d_static) {
        return vec3<f32>(0.0);
    }
    let screen = glossy_overlay_floor_screen(in, surface, pixel);
    return glossy_composite(d_static.rgb, probe.capture, probe.weight, screen, fresnel,
        texel.colour);
}

// One style's overlay addition: forward's march picks the texel (in the
// pipeline built with it), a texel of zero weight (no `_s`, at or below the
// sharpness floor, its probe's install frame, or at or past the reflection
// distance) adds nothing and reads nothing more, and the style picks where
// the reflection starts.
fn glossy_overlay_shade(in: GlossyVertexOutput, pixel: bool, march: bool,
                        normal_map: bool) -> vec3<f32> {
    let derivatives = glossy_overlay_derivatives(in);
    let depth = glossy_overlay_depth(in, derivatives, march);
    let texel = glossy_overlay_texel(depth.uv, derivatives.ddx, derivatives.ddy);
    let stack = glossy_overlay_stack(in);
    if texel.mask * stack <= 0.0 {
        return vec3<f32>(0.0);
    }
    let surface = glossy_overlay_surface(in, derivatives, depth, pixel, normal_map);
    return glossy_overlay_delta(in, texel, surface, stack);
}

// `glossy_overlay_shade` at a floor tier: the floor layer joins the probe term
// behind the same zero-weight early-out, so a texel of zero weight reads
// neither, and under the same stack weight, so the floor layer fades in and
// out with the probe term.
fn glossy_overlay_shade_floor(in: GlossyVertexOutput, pixel: bool, march: bool,
                              normal_map: bool) -> vec3<f32> {
    let derivatives = glossy_overlay_derivatives(in);
    let depth = glossy_overlay_depth(in, derivatives, march);
    let texel = glossy_overlay_texel(depth.uv, derivatives.ddx, derivatives.ddy);
    let stack = glossy_overlay_stack(in);
    if texel.mask * stack <= 0.0 {
        return vec3<f32>(0.0);
    }
    let surface = glossy_overlay_surface(in, derivatives, depth, pixel, normal_map);
    return glossy_overlay_floor_delta(in, texel, surface, pixel, stack);
}

// Added over forward's colour (src x 1 + dst x 1): forward + W x (R - D_static),
// so dynamic light, highlights and emissive never dim, and W = 0 adds zero.
// One entry per `render.reflections.style` and material form, all built at
// full init: pixel reflects once per albedo texel, from its texel-centre
// point; smooth per fragment. `fs_pixel` and `fs_smooth` march and sample the
// normal map; the `_flat` entries draw materials that never march, the
// `_plain` entries those that also bind the neutral normal placeholder.
@fragment
fn fs_pixel(in: GlossyVertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(glossy_overlay_shade(in, true, true, true), 0.0);
}

@fragment
fn fs_smooth(in: GlossyVertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(glossy_overlay_shade(in, false, true, true), 0.0);
}

@fragment
fn fs_pixel_flat(in: GlossyVertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(glossy_overlay_shade(in, true, false, true), 0.0);
}

@fragment
fn fs_smooth_flat(in: GlossyVertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(glossy_overlay_shade(in, false, false, true), 0.0);
}

@fragment
fn fs_pixel_plain(in: GlossyVertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(glossy_overlay_shade(in, true, false, false), 0.0);
}

@fragment
fn fs_smooth_plain(in: GlossyVertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(glossy_overlay_shade(in, false, false, false), 0.0);
}

// The `_floor` entries draw on frames that run the floor layer, each its
// probe-term entry with the floor layer composited on up-facing faces; every
// other face reads (0, 0) there. A frame without the floor layer draws the
// entries above, which never reach the floor layer's binding.
@fragment
fn fs_pixel_floor(in: GlossyVertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(glossy_overlay_shade_floor(in, true, true, true), 0.0);
}

@fragment
fn fs_smooth_floor(in: GlossyVertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(glossy_overlay_shade_floor(in, false, true, true), 0.0);
}

@fragment
fn fs_pixel_flat_floor(in: GlossyVertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(glossy_overlay_shade_floor(in, true, false, true), 0.0);
}

@fragment
fn fs_smooth_flat_floor(in: GlossyVertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(glossy_overlay_shade_floor(in, false, false, true), 0.0);
}

@fragment
fn fs_pixel_plain_floor(in: GlossyVertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(glossy_overlay_shade_floor(in, true, false, false), 0.0);
}

@fragment
fn fs_smooth_plain_floor(in: GlossyVertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(glossy_overlay_shade_floor(in, false, false, false), 0.0);
}
