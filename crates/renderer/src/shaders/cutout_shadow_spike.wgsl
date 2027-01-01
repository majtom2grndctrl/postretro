// Spike, not to ship: a mover's holed faces into a light's shadow map, dropping
// the texels under half alpha.
// See: context/plans/drafts/shadows-through-cutouts/live-experiment.md
//
// Groups 0 and 1 are `rigid_occluder_depth.wgsl`'s. Group 2 is the world
// material, for its diffuse alpha. The hole test reads the full-size texture
// with no filter: smaller mips lose thin bars, and the camera's cut follows the
// eye.

struct LightSpaceUniforms {
    light_proj: mat4x4<f32>,
};
@group(0) @binding(0) var<uniform> light_space: LightSpaceUniforms;

struct InstanceTransform {
    model: mat4x4<f32>,
};
@group(1) @binding(0) var<storage, read> instances: array<InstanceTransform>;

@group(2) @binding(0) var base_texture: texture_2d<f32>;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) base_uv: vec2<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(
    in: VertexInput,
    @builtin(instance_index) instance_index: u32,
) -> VertexOutput {
    var out: VertexOutput;
    let world_position = instances[instance_index].model * vec4<f32>(in.position, 1.0);
    out.clip_position = light_space.light_proj * world_position;
    out.uv = in.base_uv;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) {
    let dims = vec2<i32>(textureDimensions(base_texture, 0));
    let texel = vec2<i32>(floor(fract(in.uv) * vec2<f32>(dims)));
    if textureLoad(base_texture, min(texel, dims - 1), 0).a < 0.5 {
        discard;
    }
}
