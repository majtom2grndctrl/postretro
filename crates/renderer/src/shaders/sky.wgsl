// A sky face: its layers of pixel art, each texel switched and lit whole, then blended.
// CPU reference: crates/render-cpu/src/sky/reference.rs, step for step.
// See: context/lib/rendering_pipeline.md §7.3b
//      context/lib/resource_management.md §4.9, Patent-avoidance rules

struct Uniforms {
    view_proj: mat4x4<f32>,
};

// Rows shared by the two kinds of layer; frame.rs says what each holds.
struct SkyLayer {
    across: vec4<f32>,
    down: vec4<f32>,
    plane: vec4<f32>,
    fade: vec4<f32>,
    size: vec4<u32>,
    first: vec4<u32>,
    helpers: vec4<u32>,
    slide: vec4<i32>,
    dither: vec4<u32>,
    moon: vec4<f32>,
    glow: vec4<f32>,
    flat_light: vec4<f32>,
    streak_place: vec4<f32>,
    streak: vec4<f32>,
};

struct SkyHelper {
    turn: vec4<f32>,
    shift: vec4<f32>,
    map: vec4<u32>,
    colour: vec4<f32>,
};

struct SkyFrame {
    eye: vec4<f32>,
    zenith: vec4<f32>,
    horizon: vec4<f32>,
    counts: vec4<u32>,
    layers: array<SkyLayer, 16>,
    helpers: array<SkyHelper, 128>,
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;
@group(1) @binding(0) var<uniform> sky: SkyFrame;
@group(1) @binding(1) var<storage, read> skip_map: array<u32>;
@group(1) @binding(2) var colour_blocks: texture_2d_array<f32>;
@group(1) @binding(3) var normal_blocks: texture_2d_array<f32>;
@group(1) @binding(4) var order_blocks: texture_2d_array<u32>;

const NO_IMAGE: u32 = 0xffffffffu;

const HORIZON: u32 = 1u;
const GOES_ROUND: u32 = 2u;
const SOFT: u32 = 4u;
const STREAK_LIVE: u32 = 8u;
const PLAIN_GLOW: u32 = 16u;
const THIN_ENDS: u32 = 32u;

const STUTTER: u32 = 0u;
const FADE: u32 = 1u;
const CUT: u32 = 2u;
const STREAK: u32 = 3u;
const BLINK: u32 = 4u;

const MIXED: u32 = 0u;
const EMPTY: u32 = 1u;
const SOLID: u32 = 2u;

const OUTSIDE: u32 = 255u;
const LAST: u32 = 254u;
const STRETCH: f32 = 1.0 / 12.0;
const TONES: f32 = 11.0;
const BANDS: f32 = 11.0;
const SHARES: f32 = 256.0;
const FRAY: f32 = 0.62;
const END_SHARE: f32 = 0.1;

struct VertexOutput {
    // Invariant, as the pre-pass declares it: the sweep tests depth Equal.
    @invariant @builtin(position) position: vec4<f32>,
    @location(0) way: vec3<f32>,
};

@vertex
fn vs_main(@location(0) position: vec3<f32>) -> VertexOutput {
    var out: VertexOutput;
    out.position = uniforms.view_proj * vec4<f32>(position, 1.0);
    out.way = position - sky.eye.xyz;
    return out;
}

// The way from the eye to this point of the face, and how it changes over one
// pixel right and one down.
struct Ray {
    way: vec3<f32>,
    right: vec3<f32>,
    down: vec3<f32>,
};

struct Meeting {
    at: vec2<f32>,
    spans: vec2<f32>,
    // 0 where the layer is not met.
    fade: f32,
};

struct Lit {
    colour: vec3<f32>,
    hides: f32,
};

fn texel_address(first_block: u32, image_width: u32, x: u32, y: u32) -> vec3<u32> {
    let block = first_block + (y >> 3u) * ((image_width + 7u) >> 3u) + (x >> 3u);
    return vec3<u32>(
        ((block & 255u) << 3u) | (x & 7u),
        (((block >> 8u) & 255u) << 3u) | (y & 7u),
        block >> 16u,
    );
}

// Whole-number division is slow on a GPU. WGSL lets a float one land 2.5 ULP
// out; taken from the middle of a cell, that still finds the right whole number
// for a million and a half cells either way. By then many share a pixel.
fn wrapped(value: i32, size: i32) -> i32 {
    return value - size * i32(floor((f32(value) + 0.5) / f32(size)));
}

// How far along each axis a blend's `step` reaches, from 0. `beside` is 1 where
// the next one along has a share. The reference goes over all four and skips the
// rest: same ones, same order. Pixels near each other run a loop together, so a
// turn one of them skips still costs it.
fn neighbour(step: u32, beside: vec2<u32>) -> vec2<u32> {
    return select(vec2<u32>(0u, step), vec2<u32>(step & 1u, step >> 1u), beside.x == 1u);
}

fn progress(travel: f32, place: f32) -> f32 {
    return (travel - place * (1.0 - STRETCH)) / STRETCH;
}

// The stutter's two relightings are fixed stretches past the painted place.
fn driven(past: f32, transition: u32) -> f32 {
    if past <= 0.0 {
        return 1.0;
    }
    if transition == CUT {
        return 0.0;
    }
    if transition == FADE {
        return max(1.0 - past, 0.0);
    }
    let on = past < 0.16 || (past > 0.34 && past < 0.52) || (past > 0.80 && past < 0.90);
    return select(0.0, 1.0, on);
}

fn helper_keeps(rule: u32, amount: f32, value: f32, order: u32) -> f32 {
    let place = f32(order) / f32(LAST);
    if rule == STREAK {
        let start = place * (1.0 - amount);
        return select(0.0, 1.0, order != OUTSIDE && value > start && value < start + amount);
    }
    if order == OUTSIDE {
        return 1.0;
    }
    if rule == BLINK {
        return select(0.0, 1.0, fract(value - place) < amount);
    }
    return driven(progress(value, place), rule);
}

// The painted value of the map texel under the middle of a layer's texel.
fn order_at(index: u32, helper: u32, cell: vec2<f32>, texel: vec2<u32>) -> u32 {
    let map = sky.helpers[helper].map;
    if map.x == NO_IMAGE {
        return LAST;
    }
    let size = sky.layers[index].size;
    var at = texel;
    if (size.w & HORIZON) == 0u {
        // Still in the sky, whatever drifts beneath.
        let turn = sky.helpers[helper].turn;
        let middle = cell + 0.5;
        let under = floor(turn.xy * middle.x + turn.zw * middle.y + sky.helpers[helper].shift.xy);
        if any(under < vec2<f32>(0.0)) || any(under >= vec2<f32>(map.yz)) {
            // Beyond its map a texel goes last, and a streak never comes.
            return select(LAST, OUTSIDE, map.w == STREAK);
        }
        at = vec2<u32>(under);
    } else if any(map.yz != size.xy) {
        // On the image, and in whole numbers, as the bake's skip map reads it:
        // a class must never rest on a texel this does not read.
        at = (2u * texel + 1u) * map.yz / (2u * size.xy);
    }
    let address = texel_address(map.x, map.y, at.x, at.y);
    return textureLoad(order_blocks, address.xy, address.z, 0).r;
}

fn stepped(light: vec3<f32>) -> vec3<f32> {
    let peak = max(max(light.r, max(light.g, light.b)), 1.0e-4);
    let tone = (floor(sqrt(peak) * TONES) + 0.5) / TONES;
    return light * (tone * tone / peak);
}

// One result per texel, from its normal and its place on the sheet.
fn light_on_texel(index: u32, flags: u32, cell: vec2<f32>, slope: vec2<f32>) -> vec3<f32> {
    let normal = vec3<f32>(slope, sqrt(max(1.0 - dot(slope, slope), 0.0)));
    let moon = sky.layers[index].moon;
    let glow = sky.layers[index].glow;
    let moon_facing = max(normal.x * moon.w + normal.y * glow.w, 0.0);
    var light = moon.rgb * (0.2 + moon_facing * sqrt(moon_facing));
    if (flags & HORIZON) != 0u {
        let toward = vec3<f32>(0.0, 0.957826, 0.287348);
        return stepped(light + glow.rgb * (0.05 + 1.05 * max(dot(normal, toward), 0.0)));
    }
    let streak = sky.layers[index].streak;
    let out = (cell + 0.5 - sky.layers[index].fade.zw) * streak.w;
    let toward = normalize(vec3<f32>(out, 0.5));
    let reach = 0.3 + 0.7 * min(length(out) / 2.4, 1.0);
    light += glow.rgb * ((0.05 + 1.05 * max(dot(normal, toward), 0.0)) * reach);
    if (flags & STREAK_LIVE) != 0u {
        let to = vec3<f32>(sky.layers[index].streak_place.xy - out, -0.35);
        let squared = dot(to, to);
        let facing = max(dot(normal, to) / sqrt(squared), 0.0);
        light += streak.rgb * ((0.55 * facing * sqrt(facing) + 0.05) / (0.45 + 1.5 * squared));
    }
    return stepped(light);
}

// Glow as painted, before its helpers.
fn painted_glow(index: u32, flags: u32, texel: vec2<u32>) -> vec3<f32> {
    let image = sky.layers[index].first.z;
    if image != NO_IMAGE {
        let address = texel_address(image, sky.layers[index].size.x, texel.x, texel.y);
        let painted = textureLoad(colour_blocks, address.xy, address.z, 0).rgb;
        return painted * sky.layers[index].flat_light.w;
    }
    let plain = (flags & (PLAIN_GLOW | STREAK_LIVE)) == (PLAIN_GLOW | STREAK_LIVE);
    return select(vec3<f32>(0.0), vec3<f32>(1.0), plain);
}

// The helpers on `glow`. `lit.colour` holds glow alone.
fn switch_glow(index: u32, cell: vec2<f32>, texel: vec2<u32>, lit: Lit) -> Lit {
    var left = lit;
    let helpers = sky.layers[index].helpers;
    for (var at = helpers.x; at < helpers.x + helpers.y; at++) {
        // Most of a glow image is dark, and asks its helpers nothing.
        if max(left.colour.r, max(left.colour.g, left.colour.b)) <= 0.0 {
            break;
        }
        let order = order_at(index, at, cell, texel);
        let shift = sky.helpers[at].shift;
        let rule = sky.helpers[at].map.w;
        left.colour *= sky.helpers[at].colour.rgb * helper_keeps(rule, shift.z, shift.w, order);
    }
    return left;
}

// The helpers on `visible`, which take a texel's glow with it.
fn switch_shown(index: u32, flags: u32, cell: vec2<f32>, texel: vec2<u32>, lit: Lit) -> Lit {
    var left = lit;
    let helpers = sky.layers[index].helpers;
    let shows = helpers.x + helpers.y;
    for (var at = shows; at < shows + helpers.z; at++) {
        let order = order_at(index, at, cell, texel);
        let shift = sky.helpers[at].shift;
        let rule = sky.helpers[at].map.w;
        if (flags & SOFT) != 0u && (rule == FADE || rule == CUT) {
            // Soft alpha thins before it goes, so clouds go from their
            // edges inward.
            let gone = select(
                clamp(progress(shift.w, f32(order) / f32(LAST)), 0.0, 1.0),
                0.0,
                order == OUTSIDE,
            );
            left.hides = max(left.hides - gone, 0.0);
            left.colour *= 1.0 - gone;
        } else {
            let kept = helper_keeps(rule, shift.z, shift.w, order);
            left.hides *= kept;
            left.colour *= kept;
        }
    }
    return left;
}

// The share of its image under one cell: paint and slope weighed by how much
// each texel hides, so clear ones lend no colour.
struct Painted {
    paint: vec3<f32>,
    slope: vec2<f32>,
    glow: vec3<f32>,
    hides: f32,
};

// Adds `weight` of one image texel. A horizon layer's helpers lie on its image,
// so each of its texels is switched before it is blended.
fn add_painted(
    index: u32,
    flags: u32,
    cell: vec2<f32>,
    texel: vec2<u32>,
    weight: f32,
    before: Painted,
) -> Painted {
    var under = before;
    let size = sky.layers[index].size;
    let first = sky.layers[index].first;
    let horizon = (flags & HORIZON) != 0u;
    var tile_class = MIXED;
    if sky.counts.y != 0u {
        let tile = first.w + (texel.y >> 3u) * size.z + (texel.x >> 3u);
        tile_class = (skip_map[tile >> 4u] >> ((tile & 15u) * 2u)) & 3u;
        // An overhead streak is fixed in the sky, so it can cross clear image.
        if tile_class == EMPTY && (horizon || (flags & STREAK_LIVE) == 0u) {
            return under;
        }
    }
    let address = texel_address(first.x, size.x, texel.x, texel.y);
    let paint = textureLoad(colour_blocks, address.xy, address.z, 0);
    var lit = Lit(painted_glow(index, flags, texel), paint.a);
    if horizon {
        lit = switch_glow(index, cell, texel, lit);
        if tile_class != SOLID {
            lit = switch_shown(index, flags, cell, texel, lit);
        }
    }
    under.glow += lit.colour * weight;
    let covers = lit.hides * weight;
    if covers <= 0.0 {
        return under;
    }
    under.hides += covers;
    under.paint += paint.rgb * covers;
    if first.y != NO_IMAGE {
        let slope_address = texel_address(first.y, size.x, texel.x, texel.y);
        let slope = textureLoad(normal_blocks, slope_address.xy, slope_address.z, 0).rg;
        under.slope += (slope * 2.0 - 1.0) * covers;
    }
    return under;
}

// What a cell hides once its place in the dither, still in the sky, has thinned
// it. Clear stays clear and solid stays solid, so the skip map holds.
fn frayed(index: u32, column: i32, row: i32, hides: f32) -> f32 {
    let tile = sky.layers[index].dither;
    if tile.x == NO_IMAGE || hides <= 0.0 || hides >= 1.0 {
        return hides;
    }
    let size = sky.layers[index].size;
    // The cells either side of a ring's seam are one.
    let across = select(column, wrapped(column, i32(size.x)), (size.w & HORIZON) != 0u);
    let address = texel_address(
        tile.x,
        tile.y,
        u32(wrapped(across, i32(tile.y))),
        u32(wrapped(row, i32(tile.z))),
    );
    let order = min(textureLoad(order_blocks, address.xy, address.z, 0).r, LAST);
    let early = 1.0 - f32(order) / f32(LAST);
    return clamp(hides * (1.0 + FRAY) - early * FRAY, 0.0, 1.0);
}

// How much of a drifting horizon layer is left in `column`. Its image slides
// past ends that stay put, and would be cut off there.
fn left_at_end(flags: u32, width: u32, column: i32) -> f32 {
    if (flags & THIN_ENDS) == 0u {
        return 1.0;
    }
    let along = (f32(column) + 0.5) / f32(width);
    return smoothstep(0.0, END_SHARE, min(along, 1.0 - along));
}

// One cell: the texels its pattern has slid under it, blended by how much of
// each lies there, then lit once. The cell itself never moves.
fn shade_texel(index: u32, cell: vec2<f32>) -> Lit {
    let size = sky.layers[index].size;
    let slide = sky.layers[index].slide;
    let flags = size.w;
    let horizon = (flags & HORIZON) != 0u;
    let column = i32(cell.x);
    let row = i32(cell.y);
    // Clear above a horizon image and beside one that is no ring.
    if horizon && (row < 0
        || ((flags & GOES_ROUND) == 0u && (column < 0 || column >= i32(size.x)))) {
        return Lit(vec3<f32>(0.0), 0.0);
    }
    let part = vec2<f32>(slide.zw) / SHARES;
    var under = Painted(vec3<f32>(0.0), vec2<f32>(0.0), vec3<f32>(0.0), 0.0);
    let beside = vec2<u32>(slide.zw > vec2<i32>(0));
    let count = (1u + beside.x) * (1u + beside.y);
    for (var step = 0u; step < count; step++) {
        let back = vec2<i32>(neighbour(step, beside));
        let side = vec2<f32>(back);
        let shares = 1.0 - side + (2.0 * side - 1.0) * part;
        let weight = shares.x * shares.y;
        // Below a horizon image, its bottom row goes on down.
        let texel = vec2<i32>(
            wrapped(column - slide.x - back.x, i32(size.x)),
            select(
                wrapped(row - slide.y - back.y, i32(size.y)),
                min(row, i32(size.y) - 1),
                horizon,
            ),
        );
        under = add_painted(index, flags, cell, vec2<u32>(texel), weight, under);
    }
    var lit = Lit(under.glow, under.hides);
    // Still in the sky, so they act on what the cell shows.
    if !horizon {
        lit = switch_glow(index, cell, vec2<u32>(0u), lit);
        lit = switch_shown(index, flags, cell, vec2<u32>(0u), lit);
    }
    let left = left_at_end(flags, size.x, column);
    lit.colour *= left;
    lit.hides = frayed(index, column, row, lit.hides * left);
    if lit.hides <= 0.0 {
        return Lit(lit.colour, 0.0);
    }
    var light = sky.layers[index].flat_light.rgb;
    if sky.layers[index].first.y != NO_IMAGE {
        light = light_on_texel(index, flags, cell, under.slope / under.hides);
    }
    return Lit(under.paint / under.hides * light * lit.hides + lit.colour, lit.hides);
}

// The engine's texel-grid reconstruction: flat texels, antialiased across the seam.
fn reconstruct(at: vec2<f32>, spans: vec2<f32>) -> vec2<f32> {
    let seam = floor(at + 0.5);
    return seam + clamp((at - seam) / max(spans, vec2<f32>(1.0e-6)), vec2<f32>(-0.5), vec2<f32>(0.5));
}

// The texels round a pixel, each decided whole and then blended: a state must
// never be read from between two texels.
fn blend_texels(index: u32, at: vec2<f32>, spans: vec2<f32>) -> Lit {
    let corner = reconstruct(at, spans) - 0.5;
    let first = floor(corner);
    // Shares in 256ths add up to exactly 1, so a solid layer hides exactly
    // everything and skipping behind it changes nothing.
    let share = floor((corner - first) * SHARES) / SHARES;
    var blended = Lit(vec3<f32>(0.0), 0.0);
    let beside = vec2<u32>(share > vec2<f32>(0.0));
    let count = (1u + beside.x) * (1u + beside.y);
    for (var step = 0u; step < count; step++) {
        let side = vec2<f32>(neighbour(step, beside));
        let shares = 1.0 - side + (2.0 * side - 1.0) * share;
        let weight = shares.x * shares.y;
        let lit = shade_texel(index, first + side);
        blended.colour += lit.colour * weight;
        blended.hides += lit.hides * weight;
    }
    return blended;
}

fn meet_sheet(index: u32, ray: Ray) -> Meeting {
    let missed = Meeting(vec2<f32>(0.0), vec2<f32>(0.0), 0.0);
    let normal = sky.layers[index].plane.xyz;
    let closing = dot(normal, ray.way);
    if closing <= 0.0 || ray.way.y <= 0.0 {
        return missed;
    }
    let fade = sky.layers[index].fade.xy;
    let along = clamp((closing / length(ray.way) - fade.x) * fade.y, 0.0, 1.0);
    if along <= 0.0 {
        return missed;
    }
    let across = sky.layers[index].across;
    let down = sky.layers[index].down;
    let at = vec2<f32>(dot(across.xyz, ray.way), dot(down.xyz, ray.way)) / closing;
    let right = vec2<f32>(dot(across.xyz, ray.right), dot(down.xyz, ray.right));
    let below = vec2<f32>(dot(across.xyz, ray.down), dot(down.xyz, ray.down));
    let spans = abs((right - at * dot(normal, ray.right)) / closing)
        + abs((below - at * dot(normal, ray.down)) / closing);
    return Meeting(
        at + vec2<f32>(across.w, down.w),
        spans,
        along * along * (3.0 - 2.0 * along),
    );
}

fn meet_horizon(index: u32, ray: Ray) -> Meeting {
    let missed = Meeting(vec2<f32>(0.0), vec2<f32>(0.0), 0.0);
    let level = ray.way.xz;
    let squared = dot(level, level);
    // Straight up and down meet no ring.
    if squared <= 1.0e-9 * dot(ray.way, ray.way) {
        return missed;
    }
    let across = sky.layers[index].across;
    let down = sky.layers[index].down;
    let texels = across.w;
    let right = dot(level, across.xz);
    let toward = dot(level, down.xz);
    let along = across.y * right + down.y * toward;
    let inside = sky.layers[index].plane.x;
    let reach = (sqrt(along * along + squared * inside) - along) / squared;
    let height = f32(sky.layers[index].size.y);
    let row = height - reach * ray.way.y * texels - down.w;
    let turned = abs(level.x * ray.right.z - level.y * ray.right.x)
        + abs(level.x * ray.down.z - level.y * ray.down.x);
    let rose = abs(ray.right.y - ray.way.y * dot(level, ray.right.xz) / squared)
        + abs(ray.down.y - ray.way.y * dot(level, ray.down.xz) / squared);
    let spans = vec2<f32>(turned / squared, rose * reach) * texels;
    if row < -0.5 * spans.y {
        return missed;
    }
    let angle = atan2(across.y + reach * right, down.y + reach * toward);
    // Below the image every row is its last.
    return Meeting(
        vec2<f32>(angle * texels + sky.layers[index].fade.z, min(row, height - 0.5)),
        spans,
        1.0,
    );
}

fn backdrop(way: vec3<f32>) -> vec3<f32> {
    let steep = way.y / max(length(way.xz), 1.0e-6);
    let band = floor(clamp(steep * 0.815, -0.1, 1.6) * BANDS) / BANDS;
    return mix(sky.horizon.rgb, sky.zenith.rgb, smoothstep(-0.05, 0.6, band));
}

// Nearest layer first, each behind what is left uncovered: the same sum as
// painting from the farthest, and it stops at the first layer that hides all.
fn shade(ray: Ray) -> vec3<f32> {
    var colour = vec3<f32>(0.0);
    var uncovered = 1.0;
    for (var nearer = sky.counts.x; nearer > 0u; nearer--) {
        let index = nearer - 1u;
        var meeting: Meeting;
        if (sky.layers[index].size.w & HORIZON) != 0u {
            meeting = meet_horizon(index, ray);
        } else {
            meeting = meet_sheet(index, ray);
        }
        if meeting.fade <= 0.0 {
            continue;
        }
        let blended = blend_texels(index, meeting.at, meeting.spans);
        colour += blended.colour * (uncovered * meeting.fade);
        uncovered *= 1.0 - blended.hides * meeting.fade;
        if sky.counts.y != 0u && uncovered <= 0.0 {
            return colour;
        }
    }
    return colour + backdrop(ray.way) * uncovered;
}

fn ray_of(in: VertexOutput) -> Ray {
    return Ray(in.way, dpdx(in.way), dpdy(in.way));
}

// Forward's one and two target forms: the second, D_static, is masked off.
@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(shade(ray_of(in)), 1.0);
}

struct HighlightFreeOutput {
    @location(0) colour: vec4<f32>,
    @location(2) highlight_free: vec4<f32>,
};

// Forward's three target form: a sky has no highlight to leave out.
@fragment
fn fs_main_highlight_free(in: VertexOutput) -> HighlightFreeOutput {
    let colour = vec4<f32>(shade(ray_of(in)), 1.0);
    return HighlightFreeOutput(colour, colour);
}
