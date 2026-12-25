// Draws text shadows: one quad per letter, sampling both channels of its mask.
// See context/lib/ui.md §5.

struct UiUbo {
    viewport_size: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> ubo: UiUbo;
@group(0) @binding(1) var masks: texture_2d<f32>;
@group(0) @binding(2) var mask_sampler: sampler;

// Positions are device px, tile origins and channel sizes atlas texels.
struct Shadow {
    // min.xy, max.xy
    @location(0) rect: vec4<f32>,
    @location(1) outline_origin: vec2<f32>,
    @location(2) blur_origin: vec2<f32>,
    @location(3) outline_size: vec2<f32>,
    @location(4) blur_size: vec2<f32>,
    @location(5) tile_origin: vec2<f32>,
    // x: outline, y: blur.
    @location(6) texels_per_px: vec2<f32>,
    // Outline coverage is x + y * mask, clamped to 0..1.
    @location(7) outline_ramp: vec2<f32>,
    @location(8) strength: f32,
    @location(9) depth: f32,
    @location(10) color: vec4<f32>,
};

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) outline_texel: vec2<f32>,
    @location(1) blur_texel: vec2<f32>,
    @location(2) @interpolate(flat) outline_size: vec2<f32>,
    @location(3) @interpolate(flat) blur_size: vec2<f32>,
    @location(4) @interpolate(flat) tile_origin: vec2<f32>,
    @location(5) @interpolate(flat) outline_ramp: vec2<f32>,
    @location(6) @interpolate(flat) strength: f32,
    @location(7) @interpolate(flat) color: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, shadow: Shadow) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let pixel = mix(shadow.rect.xy, shadow.rect.zw, corners[vid]);
    let ndc = pixel / ubo.viewport_size * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    var out: VsOut;
    out.position = vec4<f32>(ndc, shadow.depth, 1.0);
    out.outline_texel = (pixel - shadow.outline_origin) * shadow.texels_per_px.x;
    out.blur_texel = (pixel - shadow.blur_origin) * shadow.texels_per_px.y;
    out.outline_size = shadow.outline_size;
    out.blur_size = shadow.blur_size;
    out.tile_origin = shadow.tile_origin;
    out.outline_ramp = shadow.outline_ramp;
    out.strength = shadow.strength;
    out.color = shadow.color;
    return out;
}

// Both channels clamp to their outer texel centres, which hold zero, so the
// quad's room for the other channel reads nothing.

fn outline_nearness(in: VsOut) -> f32 {
    let half_texel = vec2<f32>(0.5);
    let outer = max(in.outline_size - half_texel, half_texel);
    let texel = in.tile_origin + clamp(in.outline_texel, half_texel, outer);
    let uv = texel / vec2<f32>(textureDimensions(masks));
    return textureSampleLevel(masks, mask_sampler, uv, 0.0).r;
}

// Filtered here, since the mask holds square roots and a sampler would mix them
// before they are squared.
fn blur_coverage(in: VsOut) -> f32 {
    let last = in.blur_size - vec2<f32>(1.0);
    let at = clamp(in.blur_texel - vec2<f32>(0.5), vec2<f32>(0.0), last);
    let low = floor(at);
    let between = at - low;
    // The corner the four texels share.
    let uv = (in.tile_origin + low + vec2<f32>(1.0)) / vec2<f32>(textureDimensions(masks));
    // Lower left, lower right, upper right, upper left.
    let roots = textureGather(1, masks, mask_sampler, uv);
    let texels = roots * roots;
    let upper = mix(texels.w, texels.z, between.x);
    let lower = mix(texels.x, texels.y, between.x);
    return mix(upper, lower, between.y);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let outline = saturate(in.outline_ramp.x + in.outline_ramp.y * outline_nearness(in));
    let blur = blur_coverage(in);
    // The larger of the two: where they overlap, neither darkens the other.
    let coverage = max(outline, min(1.0, blur * in.strength));
    return vec4<f32>(in.color.rgb, in.color.a * coverage);
}
