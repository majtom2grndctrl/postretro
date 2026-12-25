// Kinematic ghost shader: unlit translucent mover geometry at a link's mapped model.
// See: context/lib/rendering_pipeline.md §7.9
//
// Composed with `ghost_look.wgsl` (shade, opacity), `screen_door.wgsl` and
// `material_shading.wgsl` (the shared texel reconstruction): ghosts bind no
// lights, shadows or SH, so the layout is camera (0), the world material (1)
// and the ghost instances (2). `sample_post_retro` is the kinematic brush
// pass's body verbatim, so a ghost samples its mover's texels as the mover
// does; a test pins the copies equal. Two colour fragment
// entries, one per `render.ghosts` mode, each sampling before any `discard` so
// the derivatives stay in uniform control flow; neither loops (§8 FXC).
// `fs_blend_depth` and `fs_dither_depth` are the depth-only draws' entries;
// they sample nothing. Their `_cutout_` forms, for a texture with holes, read
// its alpha.

struct CameraUniforms {
    view_proj: mat4x4<f32>,
};
@group(0) @binding(0) var<uniform> camera: CameraUniforms;

// The world material bind group the mover pass binds; only the base color and
// its sampler are read.
@group(1) @binding(0) var base_texture: texture_2d<f32>;
@group(1) @binding(5) var aniso_sampler: sampler;

struct Instance {
    model: mat4x4<f32>,
    // xy = the packed look (`GhostInstanceLook::pack`), zw = 0.
    look: vec4<u32>,
};
@group(2) @binding(0) var<storage, read> instances: array<Instance>;

// The world vertex stream; unlit, so the normal and tangent are not declared.
struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) base_uv: vec2<f32>,
};

struct VertexOutput {
    // `@invariant`: a ghost's depth-only draw and its colour draw run this
    // vertex stage in separate pipelines, and the colour draw tests `Equal`
    // against the depth the depth-only draw wrote, so clip-space Z must match
    // bit for bit (rendering_pipeline.md §7.2).
    @invariant @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) look: vec2<u32>,
};

@vertex
fn vs_main(in: VertexInput, @builtin(instance_index) instance_index: u32) -> VertexOutput {
    var out: VertexOutput;
    let instance = instances[instance_index];
    out.clip_position = camera.view_proj * (instance.model * vec4<f32>(in.position, 1.0));
    out.uv = in.base_uv;
    out.look = instance.look.xy;
    return out;
}

fn sample_post_retro(tex: texture_2d<f32>, samp: sampler, uv: vec2<f32>,
                     ddx: vec2<f32>, ddy: vec2<f32>) -> vec4<f32> {
    let dims = vec2<f32>(textureDimensions(tex, 0));
    let uv_recon = post_retro_texel_uv(uv, dims, ddx, ddy);
    return textureSampleGrad(tex, samp, uv_recon, ddx, ddy);
}

// The mover's base color at this fragment. Ghosts are flat: no Surface Depth
// march, which would need the world position and normal an unlit draw drops.
fn ghost_base(uv: vec2<f32>) -> vec4<f32> {
    return sample_post_retro(base_texture, aniso_sampler, uv, dpdx(uv), dpdy(uv));
}

// True where the screen door drops this pixel: the presented opacity is at
// or under the pixel's threshold. `fs_dither` and `fs_dither_depth` share it,
// so the depth-only draw writes depth at exactly the pixels the colour draw
// keeps.
fn screen_door_drops(look: vec2<u32>, position: vec4<f32>) -> bool {
    return ghost_opacity(look) <= screen_door_threshold(vec2<u32>(position.xy));
}

// `render.ghosts: "blend"`: SrcAlpha / OneMinusSrcAlpha at the presented opacity.
@fragment
fn fs_blend(in: VertexOutput) -> @location(0) vec4<f32> {
    let base = ghost_base(in.uv);
    return vec4<f32>(ghost_shade(base.rgb, in.look), ghost_opacity(in.look));
}

// `render.ghosts: "dither"`: blend off; a pixel draws opaque when the presented
// opacity exceeds its screen-door threshold.
@fragment
fn fs_dither(in: VertexOutput) -> @location(0) vec4<f32> {
    let base = ghost_base(in.uv);
    let color = ghost_shade(base.rgb, in.look);
    if screen_door_drops(in.look, in.clip_position) {
        discard;
    }
    return vec4<f32>(color, 1.0);
}

// A ghost's depth-only draw: its pipeline masks every colour write, so the
// returned colour is never stored; the entries exist so the draw shares the
// colour draws' pass. Blend's writes depth at every fragment.
@fragment
fn fs_blend_depth(in: VertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(0.0);
}

// Dither's writes depth only where `fs_dither` keeps the pixel, so a pixel a
// near ghost drops never hides a farther ghost that keeps it.
@fragment
fn fs_dither_depth(in: VertexOutput) -> @location(0) vec4<f32> {
    if screen_door_drops(in.look, in.clip_position) {
        discard;
    }
    return vec4<f32>(0.0);
}

// True in a cutout's hole, by the alpha test the mover's own depth makes. The
// ghost is flat, so its texel is the one its colour draw reads.
fn ghost_hole(uv: vec2<f32>) -> bool {
    return ghost_base(uv).a < 0.5;
}

// The two depth entries for a cutout. A hole writes no depth, so the colour
// draw's `Equal` fails there and what is behind stays.
@fragment
fn fs_blend_cutout_depth(in: VertexOutput) -> @location(0) vec4<f32> {
    if ghost_hole(in.uv) {
        discard;
    }
    return vec4<f32>(0.0);
}

@fragment
fn fs_dither_cutout_depth(in: VertexOutput) -> @location(0) vec4<f32> {
    let hole = ghost_hole(in.uv);
    if hole || screen_door_drops(in.look, in.clip_position) {
        discard;
    }
    return vec4<f32>(0.0);
}
