// Cutout depth pre-pass — the pre-pass's second sweep, over the buckets whose
// texture is a cutout: a texel under half alpha writes no depth, so forward,
// testing `Equal`, never shades it and draws no `discard` of its own.
// See: context/lib/rendering_pipeline.md §7.2, §7.3 (Surface Depth)
//
// Composed with `material_shading.wgsl` (the shared texel reconstruction),
// `surface_depth.wgsl` (forward's march) and `cutout_fill.wgsl` (the far holes
// that are drawn shut). Opaque buckets keep `depth_prepass.wgsl` and run no
// fragment stage.

struct Uniforms {
    // The leading fields of forward's group 0; a larger buffer may be bound.
    view_proj: mat4x4<f32>,
    camera_position: vec3<f32>,
};
@group(0) @binding(0) var<uniform> uniforms: Uniforms;

// The world material bind group forward binds: the diffuse and its sampler for
// the cut, the specular slot's height and the material's Surface Depth words
// for the march to it.
@group(1) @binding(0) var base_texture: texture_2d<f32>;
@group(1) @binding(2) var spec_texture: texture_2d<f32>;
// forward.wgsl's `MaterialUniform`, member for member. The player's switch
// rewrites the Surface Depth words live, so both passes flatten on one frame.
struct MaterialUniform {
    shininess: f32,
    emissive_strength: f32,
    surface_depth_peak_raise: f32,
    surface_depth_trough: f32,
    surface_depth_meters: f32,
    surface_depth_fade_distance: f32,
    surface_depth_quantize_levels: f32,
    surface_depth_march: u32,
};
@group(1) @binding(3) var<uniform> material: MaterialUniform;
@group(1) @binding(5) var aniso_sampler: sampler;

// The leading attributes of forward's vertex stream.
struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) base_uv: vec2<f32>,
    @location(2) normal_oct: vec2<u32>,
};

struct VertexOutput {
    // `@invariant` over forward's own expression, as in `depth_prepass.wgsl`:
    // forward's `Equal` test needs this Z bit for bit.
    @invariant @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    // Interpolated as forward's, so the march reads forward's inputs.
    @location(1) world_position: vec3<f32>,
    @location(2) world_normal: vec3<f32>,
};

// forward.wgsl's `oct_decode`, statement for statement.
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
    return out;
}

// forward.wgsl's `sample_post_retro`, statement for statement: the cut falls
// on the texels forward shows.
fn sample_post_retro(tex: texture_2d<f32>, samp: sampler, uv: vec2<f32>,
                     ddx: vec2<f32>, ddy: vec2<f32>) -> vec4<f32> {
    let dims = vec2<f32>(textureDimensions(tex, 0));
    let uv_recon = post_retro_texel_uv(uv, dims, ddx, ddy);
    return textureSampleGrad(tex, samp, uv_recon, ddx, ddy);
}

@fragment
fn fs_main(in: VertexOutput) {
    // The head of `forward_shade` in forward's cutout copy, statement for
    // statement, down to `shade_uv`: the cut reads the texel forward will shade.
    // A flat material, or Surface Depth at Off, returns `in.uv` from the march's
    // first test.
    let ddx = dpdx(in.uv);
    let ddy = dpdy(in.uv);
    let ddx_world = dpdx(in.world_position);
    let ddy_world = dpdy(in.world_position);

    let mesh_n = normalize(in.world_normal);

    let view_vector = uniforms.camera_position - in.world_position;
    let view_distance = length(view_vector);
    let V = normalize(view_vector);

    // The march fades by the fill, so its cutout form takes it first
    // (`render/cutout_fill.rs`).
    let cutout = cutout_fill(ddx, ddy, ddx_world, ddy_world, mesh_n, V, view_distance);
    let depth = surface_depth_resolve(
        cutout.amount,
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

    // A hole its walls close is kept whole. Past a few texels a pixel the
    // filtered alpha averages bars with holes, so it would cut a ray that struck
    // a wall.
    if cutout.amount <= 0.0
        && sample_post_retro(base_texture, aniso_sampler, shade_uv, ddx, ddy).a < 0.5 {
        discard;
    }
}
