// Cutout depth pre-pass — the pre-pass's second sweep, over the buckets whose
// texture is a cutout: a texel under half alpha writes no depth, so forward,
// testing `Equal`, never shades it and draws no `discard` of its own.
// See: context/lib/rendering_pipeline.md §7.2
//
// Composed with `material_shading.wgsl` (the shared texel reconstruction).
// Opaque buckets keep `depth_prepass.wgsl` and run no fragment stage.

struct Uniforms {
    // The leading field of forward's group 0; a larger buffer may be bound.
    view_proj: mat4x4<f32>,
};
@group(0) @binding(0) var<uniform> uniforms: Uniforms;

// The world material bind group forward binds; only the diffuse and its
// sampler are read.
@group(1) @binding(0) var base_texture: texture_2d<f32>;
@group(1) @binding(5) var aniso_sampler: sampler;

// The leading attributes of forward's vertex stream.
struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) base_uv: vec2<f32>,
};

struct VertexOutput {
    // `@invariant` over forward's own expression, as in `depth_prepass.wgsl`:
    // forward's `Equal` test needs this Z bit for bit.
    @invariant @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = uniforms.view_proj * vec4<f32>(in.position, 1.0);
    out.uv = in.base_uv;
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
    // Derivatives of the unmarched UV, as forward takes them.
    let ddx = dpdx(in.uv);
    let ddy = dpdy(in.uv);
    // Surface Depth would march here, before the sample, as forward's
    // `shade_uv` does. This sweep reads the flat surface.
    let shade_uv = in.uv;
    if sample_post_retro(base_texture, aniso_sampler, shade_uv, ddx, ddy).a < 0.5 {
        discard;
    }
}
