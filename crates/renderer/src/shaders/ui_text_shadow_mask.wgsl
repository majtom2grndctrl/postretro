// Builds text-shadow masks in two axis passes over one tile per letter. Each
// tile holds two channels from the same corner, each at its own resolution:
// r is the outline's (distance to the letter, 1 on it and 0 out of reach) and
// g the blur's (the square root of Gaussian coverage: a style can multiply faint
// coverage by 4, which would show plain 8-bit steps). See context/lib/ui.md §5.

// Loop bounds, set from the sample cap in `text_shadow/mask_plan.rs`.
override MAX_OUTLINE_RADIUS: i32;
override MAX_BLUR_RADIUS: i32;
override ATLAS_SIZE: f32;

// The horizontal pass reads letter coverage (r at the outline's resolution, g
// at the blur's). The vertical pass reads the horizontal one's output.
@group(0) @binding(0) var source: texture_2d<f32>;

struct Tile {
    // xy: first texel in the scratch textures, zw: in the atlas.
    @location(0) origins: vec4<u32>,
    // xy: the outline channel's size, zw: the blur channel's.
    @location(1) sizes: vec4<u32>,
    // x: outline, y: blur.
    @location(2) radii: vec2<u32>,
    @location(3) sigma: f32,
};

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) target_origin: vec2<i32>,
    @location(1) @interpolate(flat) source_origin: vec2<i32>,
    @location(2) @interpolate(flat) outline_size: vec2<i32>,
    @location(3) @interpolate(flat) blur_size: vec2<i32>,
    @location(4) @interpolate(flat) radii: vec2<i32>,
    @location(5) @interpolate(flat) sigma: f32,
};

fn tile_quad(vid: u32, tile: Tile, target_origin: vec2<u32>, target_size: vec2<f32>) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let size = vec2<f32>(max(tile.sizes.xy, tile.sizes.zw));
    let texel = vec2<f32>(target_origin) + corners[vid] * size;
    let ndc = texel / target_size * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    var out: VsOut;
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.target_origin = vec2<i32>(target_origin);
    out.source_origin = vec2<i32>(tile.origins.xy);
    out.outline_size = vec2<i32>(tile.sizes.xy);
    out.blur_size = vec2<i32>(tile.sizes.zw);
    out.radii = min(vec2<i32>(tile.radii), vec2<i32>(MAX_OUTLINE_RADIUS, MAX_BLUR_RADIUS));
    out.sigma = tile.sigma;
    return out;
}

@vertex
fn vs_horizontal(@builtin(vertex_index) vid: u32, tile: Tile) -> VsOut {
    // Both scratch textures share one size and one tile layout.
    return tile_quad(vid, tile, tile.origins.xy, vec2<f32>(textureDimensions(source)));
}

@vertex
fn vs_vertical(@builtin(vertex_index) vid: u32, tile: Tile) -> VsOut {
    return tile_quad(vid, tile, tile.origins.zw, vec2<f32>(ATLAS_SIZE));
}

fn inside(texel: vec2<i32>, size: vec2<i32>) -> bool {
    return all(texel >= vec2<i32>(0)) && all(texel < size);
}

// Zero outside the channel, so a neighbouring tile never bleeds in.
fn load(in: VsOut, texel: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    if (!inside(texel, size)) {
        return vec4<f32>(0.0);
    }
    return textureLoad(source, in.source_origin + texel, 0);
}

// `rooted`: the source holds square roots of coverage.
fn blurred(in: VsOut, texel: vec2<i32>, axis: vec2<i32>, rooted: bool) -> f32 {
    if (!inside(texel, in.blur_size)) {
        return 0.0;
    }
    let falloff = -0.5 / max(in.sigma * in.sigma, 1e-6);
    var sum = 0.0;
    var weights = 0.0;
    for (var i = -in.radii.y; i <= in.radii.y; i++) {
        let weight = exp(f32(i * i) * falloff);
        let stored = load(in, texel + axis * i, in.blur_size).g;
        sum += weight * select(stored, stored * stored, rooted);
        weights += weight;
    }
    return sum / weights;
}

// Distances run from texel centre to the ink's edge plus half a texel, so a
// texel the letter covers by `a` puts that edge `1 - a` away from its centre.

// r: distance to the nearest ink in another column of this row, as
// `1 - distance / far`. a: the most coverage in that column and the two beside
// it. b: this texel's own coverage.
// A partly covered texel does not say which way its edge faces. Beside a stem,
// the next column is solid and the edge faces sideways, as r has it. Where a
// flat top crosses the row, every column has the same coverage, and the
// vertical pass measures up from it.
@fragment
fn fs_horizontal(in: VsOut) -> @location(0) vec4<f32> {
    let texel = vec2<i32>(floor(in.position.xy)) - in.target_origin;
    var out = vec4<f32>(0.0, sqrt(blurred(in, texel, vec2<i32>(1, 0), false)), 0.0, 0.0);
    if (inside(texel, in.outline_size)) {
        let far = f32(in.radii.x + 1);
        var nearest = far;
        var nearest_column = in.radii.x;
        var before = 0.0;
        for (var i = -in.radii.x; i <= in.radii.x; i++) {
            let ink = load(in, texel + vec2<i32>(i, 0), in.outline_size).r;
            let distance = f32(abs(i)) + 1.0 - ink;
            if (i == 0) {
                out.b = ink;
            }
            if (i != 0 && ink > 0.0 && distance < nearest) {
                nearest = distance;
                nearest_column = i;
                out.a = max(before, ink);
            } else if (i == nearest_column + 1) {
                out.a = max(out.a, ink);
            }
            before = ink;
        }
        out.r = 1.0 - nearest / far;
    }
    return out;
}

@fragment
fn fs_vertical(in: VsOut) -> @location(0) vec2<f32> {
    let texel = vec2<i32>(floor(in.position.xy)) - in.target_origin;
    var out = vec2<f32>(0.0, sqrt(blurred(in, texel, vec2<i32>(0, 1), true)));
    if (inside(texel, in.outline_size)) {
        let far = f32(in.radii.x + 1);
        var nearest = far;
        for (var i = -in.radii.x; i <= in.radii.x; i++) {
            let row = load(in, texel + vec2<i32>(0, i), in.outline_size);
            if (row.b > 0.0) {
                nearest = min(nearest, f32(abs(i)) + 1.0 - row.b);
            }
            if (row.r > 0.0) {
                let aside = length(vec2<f32>((1.0 - row.r) * far, f32(i)));
                nearest = min(nearest, max(aside, f32(abs(i)) + 1.0 - row.a));
            }
        }
        out.r = 1.0 - nearest / far;
    }
    return out;
}
