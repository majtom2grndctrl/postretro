// Shared octahedral irradiance atlas sampling helper (binding-agnostic).
// See: context/lib/rendering_pipeline.md §4, §8

const SH_DEPTH_MIN_VARIANCE_M2: f32 = 1.0e-4;
const SH_DEPTH_BIAS_CELL_FRACTION: f32 = 0.05;
const SH_DEPTH_MIN_VISIBILITY: f32 = 0.03;
const SH_WEIGHT_EPSILON: f32 = 1.0e-5;
const SH_AFFINITY_FACTOR: u32 = 4u;
// Moment texel G (id 59 reference): the raw sign bit flags a tile, whose index
// is the low 15 bits; clear, G is the probe's averaged E[d²] f16 bits. Tiles
// are 8×8 octahedral interiors with a one-texel border, laid out a power of two
// tiles per row (`depth_tile_row_shift`) in `sh_depth_tiles`.
const SH_DEPTH_TILE_REFERENCE_FLAG: u32 = 0x8000u;
const SH_DEPTH_TILE_INDEX_MASK: u32 = 0x7fffu;
const SH_DEPTH_TILE_EDGE: f32 = 8.0;
const SH_DEPTH_TILE_BORDER: f32 = 1.0;
const SH_DEPTH_TILE_BORDERED_EDGE: u32 = 10u;

fn sh_probe_depth_bias() -> f32 {
    let cell_min = min(min(sh_grid.cell_size.x, sh_grid.cell_size.y), sh_grid.cell_size.z);
    return max(cell_min, 0.0) * SH_DEPTH_BIAS_CELL_FRACTION;
}

// Valid only for an untiled probe (G sign bit clear); a tiled probe's G holds a
// tile reference, not E[d^2].
fn sh_depth_moment_pair(packed: vec4<u32>) -> vec2<f32> {
    return unpack2x16float(packed.r | (packed.g << 16u));
}

fn sh_indirection_from_moment_texel(packed: vec4<u32>) -> ShProbeIndirection {
    return decode_sh_probe_indirection(packed.b | (packed.a << 16u));
}

fn sh_probe_indirection(idx: vec3<i32>) -> ShProbeIndirection {
    return sh_indirection_from_moment_texel(textureLoad(sh_depth_moments, idx, 0));
}

// The one Chebyshev weight every depth-aware path applies, from either moment
// source: continuous, floored at the minimum visibility, never a binary cut.
fn sh_chebyshev_visibility(moments: vec2<f32>, distance: f32) -> f32 {
    let mean = moments.x;
    let mean2 = moments.y;
    let variance = max(mean2 - mean * mean, SH_DEPTH_MIN_VARIANCE_M2);
    let delta = max(distance - mean - sh_probe_depth_bias(), 0.0);
    let visibility = select(1.0, variance / (variance + delta * delta), delta > 0.0);
    return clamp(visibility, SH_DEPTH_MIN_VISIBILITY, 1.0);
}

// `(E[d], E[d²])` of depth tile `tile` toward `to_sample` (probe → shaded
// point, unnormalized). Shift, mask and one multiply find the tile; the
// uniform's reciprocal extent replaces a texture-size query.
fn sh_depth_tile_moments(tile: u32, to_sample: vec3<f32>) -> vec2<f32> {
    let shift = sh_grid.depth_tile_row_shift;
    let column = tile & ((1u << shift) - 1u);
    let row = tile >> shift;
    let origin = vec2<f32>(vec2<u32>(column, row) * SH_DEPTH_TILE_BORDERED_EDGE);
    let texel = origin
        + vec2<f32>(SH_DEPTH_TILE_BORDER)
        + oct_encode_l1(to_sample) * SH_DEPTH_TILE_EDGE;
    let uv = texel * vec2<f32>(sh_grid.depth_tile_inv_width, sh_grid.depth_tile_inv_height);
    return textureSampleLevel(sh_depth_tiles, sh_atlas_sampler, uv, 0.0).xy;
}

// Tile presence only picks which moments a probe weighs with; every probe
// keeps its continuous weight.
fn sh_corner_depth_visibility(idx: vec3<i32>, sample_world: vec3<f32>, is_valid: bool) -> f32 {
    if (!is_valid) {
        return 0.0;
    }

    let packed = textureLoad(sh_depth_moments, idx, 0);
    let probe_world = sh_grid.grid_origin + vec3<f32>(idx) * sh_grid.cell_size;
    let to_sample = sample_world - probe_world;
    let distance = length(to_sample);
    var moments = sh_depth_moment_pair(packed);
    if ((packed.g & SH_DEPTH_TILE_REFERENCE_FLAG) != 0u) {
        moments = sh_depth_tile_moments(packed.g & SH_DEPTH_TILE_INDEX_MASK, to_sample);
    }
    return sh_chebyshev_visibility(moments, distance);
}

struct ShDirPair {
    a: vec3<f32>,
    b: vec3<f32>,
}

// Hand-mirrored from the Rust octahedral encoder. Source of truth for the
// shared convention is `octahedral_oct_uv_matches_wgsl_reference` in
// `crates/level-format/src/octahedral.rs`: if you change this mapping (L1
// projection, the `z < 0` fold, or the `* 0.5 + 0.5` remap), update that test's
// reference UVs to match, or the two sides will silently drift.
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

// `oct_encode_unquantized` without the normalize: the L1 divide already
// projects any nonzero direction onto the octahedron. Depth tiles call it per
// corner, where the normalize was measurable on the Mac.
fn oct_encode_l1(dir: vec3<f32>) -> vec2<f32> {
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

fn sh_corner_offset(corner: u32) -> vec3<u32> {
    return vec3<u32>(
        corner & 1u,
        (corner >> 1u) & 1u,
        (corner >> 2u) & 1u,
    );
}

fn sh_corner_index(gi: vec3<u32>, corner_offset: vec3<u32>) -> vec3<i32> {
    let gmax = vec3<i32>(sh_grid.grid_dimensions) - vec3<i32>(1);
    return clamp(vec3<i32>(gi + corner_offset), vec3<i32>(0), gmax);
}

struct ProbeAtlasLocation {
    layer: u32,
    tile_origin: vec2<u32>,
};

// (value / divisor, value % divisor), exact while the quotient stays under
// 2^16; an atlas's layer and row counts are texture extents, far below that. The
// GPU has no integer divide; its emulation, run per stored tile, was measurable
// on the Mac. The float quotient is off by at most one, which the two selects
// put right.
fn sh_slot_div_rem(value: u32, divisor: u32) -> vec2<u32> {
    var quotient = u32(f32(value) / f32(divisor));
    quotient = quotient - select(0u, 1u, quotient * divisor > value);
    quotient = quotient + select(0u, 1u, value - quotient * divisor >= divisor);
    return vec2<u32>(quotient, value - quotient * divisor);
}

fn probe_slot_location(slot: u32) -> ProbeAtlasLocation {
    let layer = sh_slot_div_rem(slot, max(sh_grid.tiles_per_layer, 1u));
    let row = sh_slot_div_rem(layer.y, max(sh_grid.atlas_tiles_per_row, 1u));
    return ProbeAtlasLocation(
        layer.x,
        vec2<u32>(
            row.y * sh_grid.physical_tile_stride,
            row.x * sh_grid.physical_tile_stride,
        ),
    );
}

// What every stored tile read in one direction shares: the texel offset inside
// a tile and the atlas extent. An L1 read makes it once for its eight tiles.
struct ShTileLookup {
    offset: vec2<f32>,
    atlas_dimensions: vec2<f32>,
}

fn sh_tile_lookup(atlas: texture_2d_array<f32>, dir: vec3<f32>) -> ShTileLookup {
    let oct = oct_encode_unquantized(dir);
    let interior = max(sh_grid.tile_interior, 1u);
    // Mirror `irradiance_interior_texel_direction`: interior texel centers
    // live at `border + (i + 0.5)`, so the inverse sample coordinate is
    // `border + oct * interior`. The 1-texel copied border catches seam taps.
    let offset = vec2<f32>(f32(sh_grid.tile_border)) + oct * vec2<f32>(f32(interior));
    // The direct BC6H atlas can have right/bottom block padding, so normalize by
    // the sampled texture's physical extent rather than logical grid dimensions.
    return ShTileLookup(offset, vec2<f32>(max(textureDimensions(atlas), vec2<u32>(1u))));
}

fn sample_probe_atlas_tile(
    atlas: texture_2d_array<f32>,
    slot: u32,
    lookup: ShTileLookup,
) -> vec4<f32> {
    let location = probe_slot_location(slot);
    let uv = (vec2<f32>(location.tile_origin) + lookup.offset) / lookup.atlas_dimensions;
    return textureSampleLevel(atlas, sh_atlas_sampler, uv, i32(location.layer), 0.0);
}

// Atlas-parameterized stored-slot fetch. Indirect and direct atlas tiles share
// the same word-derived slot geometry, while their physical extents may differ.
fn sample_probe_atlas_slot(atlas: texture_2d_array<f32>, slot: u32, dir: vec3<f32>) -> vec4<f32> {
    return sample_probe_atlas_tile(atlas, slot, sh_tile_lookup(atlas, dir));
}

fn sh_node_probe_edge(scale: u32) -> u32 {
    return SH_AFFINITY_FACTOR << scale;
}

fn sh_l1_local(idx: vec3<i32>, scale: u32) -> vec3<u32> {
    // A node edge is a power of two, so the mask is the remainder.
    return vec3<u32>(idx) & vec3<u32>(sh_node_probe_edge(scale) - 1u);
}

// Exact WGSL mirror of `sh_reconstruct::node_l1_corner_weight`. `corner`
// follows x-fastest order, and a zero-alpha stored tile is absent.
fn sh_l1_corner_weight(local_coord: vec3<u32>, corner: u32, scale: u32) -> f32 {
    let node_probe_edge = sh_node_probe_edge(scale);
    let fraction = vec3<f32>(local_coord) / f32(node_probe_edge - 1u);
    let high = sh_corner_offset(corner) != vec3<u32>(0u);
    let axis = select(vec3<f32>(1.0) - fraction, fraction, high);
    return axis.x * axis.y * axis.z;
}

fn sample_l1_probe_atlas(
    atlas: texture_2d_array<f32>,
    idx: vec3<i32>,
    slot: u32,
    scale: u32,
    dir: vec3<f32>,
) -> vec4<f32> {
    let local = sh_l1_local(idx, scale);
    let lookup = sh_tile_lookup(atlas, dir);
    var sum = vec3<f32>(0.0);
    var weight_sum = 0.0;
    for (var corner: u32 = 0u; corner < 8u; corner = corner + 1u) {
        let weight = sh_l1_corner_weight(local, corner, scale);
        if (weight <= 0.0) {
            continue;
        }
        let sample = sample_probe_atlas_tile(atlas, slot + corner, lookup);
        let present_weight = weight * sample.a;
        sum = sum + present_weight * max(sample.rgb, vec3<f32>(0.0));
        weight_sum = weight_sum + present_weight;
    }
    if (weight_sum < SH_WEIGHT_EPSILON) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(sum / weight_sum, 1.0);
}

fn sample_probe_atlas_resolved(
    atlas: texture_2d_array<f32>,
    idx: vec3<i32>,
    indirection: ShProbeIndirection,
    dir: vec3<f32>,
) -> vec4<f32> {
    if (!indirection.valid) {
        return vec4<f32>(0.0);
    }
    if (indirection.level == 1u) {
        return sample_l1_probe_atlas(atlas, idx, indirection.slot, indirection.scale, dir);
    }
    if (indirection.level == 0u || indirection.level == 2u) {
        return sample_probe_atlas_slot(atlas, indirection.slot, dir);
    }
    return vec4<f32>(0.0);
}

// Public, atlas-parameterized resolver. Its signature stays stable for every
// reader; validity is derived from the carried word, never composed alpha.
fn sample_probe_atlas_tex(atlas: texture_2d_array<f32>, idx: vec3<i32>, dir: vec3<f32>) -> vec4<f32> {
    return sample_probe_atlas_resolved(atlas, idx, sh_probe_indirection(idx), dir);
}

fn sample_probe_atlas(idx: vec3<i32>, dir: vec3<f32>) -> vec4<f32> {
    return sample_probe_atlas_tex(sh_total_atlas, idx, dir);
}

fn sh_trilinear_weight(corner_offset: vec3<u32>, gfrac: vec3<f32>) -> f32 {
    let high = corner_offset > vec3<u32>(0u);
    let axis = select(vec3<f32>(1.0) - gfrac, gfrac, high);
    return axis.x * axis.y * axis.z;
}

// How a receiver weighs a probe behind its own geometric plane.
// None: no backface term (billboards, skinned meshes, fluid vertices' fog).
const SH_BACKFACE_NONE: u32 = 0u;
// Static world receivers: a probe behind the plane weighs 0 (`max(dot, 0)`).
const SH_BACKFACE_HARD: u32 = 1u;
// Mover receivers: a smooth ramp of the
// probe's signed distance from the SURFACE point along the receiver's
// geometric normal, floored so no probe ever weighs 0. Behind the surface and
// at it a probe weighs the floor; it rises by smoothstep to 1 + floor at
// SH_MOVER_BACKFACE_RAMP_CELLS in front. The term reads only the fragment's
// own position and geometric normal, never mover, probe-flag or light state.
//
// Why the surface point: the form it replaces, ((dot + 1) / 2)⁸ of the unit
// direction from the lookup point 0.1 cell off the face, fell to the floor for
// a probe layer exactly where the lookup crossed it, which is where that
// layer's trilinear weight peaks. Renormalisation then handed a moving face to
// the next layer within 1-3 frames, a visible step at every lattice crossing.
// Measured from the surface, a probe's weight moves continuously as the face
// travels, so a moving face no longer steps at each lattice crossing, and the
// hand-over spreads over the ramp's width of travel. The ramp at the old
// 0.1-cell offset was worse than the old form, and the larger offset alone only
// moved the step. Near-face probes still need the low end:
// posed rays that start inside a posed brush bake dark values a hair off the
// face, and those must not darken the face itself.
const SH_BACKFACE_SMOOTH: u32 = 2u;
// The smooth form's floor: the same 0.03 every valid probe keeps under depth
// visibility, so a probe behind the receiver still contributes (ip-372
// lever 3: never 0).
const SH_BACKFACE_SMOOTH_FLOOR: f32 = 0.03;
// How far the mover pass lifts its SH lookup off the surface, in cells, along
// the (normal-mapped) offset normal (`kinematic_brush.wgsl`). Static receivers
// keep 0.1.
const SH_MOVER_LOOKUP_OFFSET_CELLS: f32 = 0.4;
// The smooth form's ramp width, in cells of the grid's largest axis. It ends at
// the lookup offset by design: a probe beyond the lookup point weighs in full,
// one behind the surface weighs the floor, and one between is ramped. That holds
// for cubic cells (the ramp uses the largest axis, the lift each axis). At the
// grid border the clamped lookup makes the height approximate; the floor still
// holds.
const SH_MOVER_BACKFACE_RAMP_CELLS: f32 = SH_MOVER_LOOKUP_OFFSET_CELLS;
// The current SH lookup point's height above the receiver's geometric plane,
// in world units: dot(lookup - surface, geometric normal). Only the smooth
// (mover) form reads it, to measure each probe from the surface point while
// the shared corner helpers carry only the lookup point. The mover pass sets
// it before each SH read; every other pass leaves it at 0 and passes the hard
// or no backface form.
var<private> sh_receiver_lookup_lift: f32 = 0.0;

fn sh_backface_weight(
    corner_offset: vec3<u32>,
    gfrac: vec3<f32>,
    geo_normal: vec3<f32>,
    backface_mode: u32,
) -> f32 {
    if (backface_mode == SH_BACKFACE_NONE) {
        return 1.0;
    }

    // From the lookup point to the probe.
    let dir_to_probe = (vec3<f32>(corner_offset) - gfrac) * sh_grid.cell_size;
    if (backface_mode == SH_BACKFACE_SMOOTH) {
        let cell = max(max(sh_grid.cell_size.x, sh_grid.cell_size.y), sh_grid.cell_size.z);
        // The probe's signed distance from the surface point, in cells.
        let height_cells = (dot(dir_to_probe, geo_normal) + sh_receiver_lookup_lift) / cell;
        let r = clamp(height_cells / SH_MOVER_BACKFACE_RAMP_CELLS, 0.0, 1.0);
        return r * r * (3.0 - 2.0 * r) + SH_BACKFACE_SMOOTH_FLOOR;
    }
    return max(dot(dir_to_probe, geo_normal), 0.0);
}

fn sh_probe_weight(
    idx: vec3<i32>,
    corner_offset: vec3<u32>,
    gfrac: vec3<f32>,
    sample_world: vec3<f32>,
    geo_normal: vec3<f32>,
    is_valid: bool,
    backface_mode: u32,
    use_depth_visibility: bool,
    probe_occlusion_enabled: bool,
) -> f32 {
    let validity = select(0.0, 1.0, is_valid);
    let trilinear = sh_trilinear_weight(corner_offset, gfrac);
    let backface = sh_backface_weight(corner_offset, gfrac, geo_normal, backface_mode);
    // A weight already exactly zero needs no depth read. Depth visibility itself
    // never reaches zero for a valid probe.
    if (trilinear * validity * backface <= 0.0) {
        return 0.0;
    }
    var depth_visibility = 1.0;
    if (use_depth_visibility && probe_occlusion_enabled) {
        depth_visibility = sh_corner_depth_visibility(idx, sample_world, is_valid);
    }
    return trilinear * validity * backface * depth_visibility;
}

struct ShWholeCellResolution {
    available: bool,
    level: u32,
    scale: u32,
    slot: u32,
};

// The whole-cell path is legal only when all eight base lattice corners stay
// within one aligned node. Face/edge/corner straddles use the per-corner path:
// node-face weights still cap the union at eight distinct tiles.
//
// Every valid probe of a merged node carries that node's word, so the cell's
// first valid probe names the node and the cell's near and far corners bound it.
fn sh_whole_cell_resolution(gi: vec3<u32>) -> ShWholeCellResolution {
    let near = sh_corner_index(gi, vec3<u32>(0u));
    let far = sh_corner_index(gi, vec3<u32>(1u));
    var word = sh_probe_indirection(near);
    for (var c: u32 = 1u; c < 8u && !word.valid; c = c + 1u) {
        word = sh_probe_indirection(sh_corner_index(gi, sh_corner_offset(c)));
    }
    let merged = word.valid && (word.level == 1u || word.level == 2u);
    // log2 of the node's probe edge, `SH_AFFINITY_FACTOR << scale`.
    let node_shift = vec3<u32>(firstTrailingBit(sh_node_probe_edge(word.scale)));
    let one_node = all((vec3<u32>(near) >> node_shift) == (vec3<u32>(far) >> node_shift));
    return ShWholeCellResolution(merged && one_node, word.level, word.scale, word.slot);
}

fn sh_whole_cell_weight_sum(
    gi: vec3<u32>,
    gfrac: vec3<f32>,
    sample_world: vec3<f32>,
    geo_normal: vec3<f32>,
    backface_mode: u32,
    use_depth_visibility: bool,
    probe_occlusion_enabled: bool,
) -> f32 {
    var sum = 0.0;
    for (var c: u32 = 0u; c < 8u; c = c + 1u) {
        let corner_offset = sh_corner_offset(c);
        let idx = sh_corner_index(gi, corner_offset);
        let indirection = sh_probe_indirection(idx);
        sum = sum + sh_probe_weight(
            idx, corner_offset, gfrac, sample_world, geo_normal, indirection.valid,
            backface_mode, use_depth_visibility, probe_occlusion_enabled,
        );
    }
    return sum;
}

// The cell's probe weights folded onto the node. A probe's eight node-corner
// weights are products of its node-local fractions, so the weighted sum over the
// cell's probes needs only w * {1, x, y, xy} (`low`) and w * z * {1, x, y, xy}
// (`high`).
struct ShNodeWeights {
    low: vec4<f32>,
    high: vec4<f32>,
}

fn sh_node_fold(weights: ShNodeWeights, weight: f32, fraction: vec3<f32>) -> ShNodeWeights {
    let terms = weight * vec4<f32>(1.0, fraction.x, fraction.y, fraction.x * fraction.y);
    return ShNodeWeights(weights.low + terms, weights.high + fraction.z * terms);
}

const SH_NODE_CORNERS_ALL: u32 = 0xffu;

// The part of a probe's node-corner weights that falls on `present` corners, one
// bit per stored corner.
fn sh_l1_present_share(local: vec3<u32>, present: u32, scale: u32) -> f32 {
    var share = 0.0;
    for (var corner: u32 = 0u; corner < 8u; corner = corner + 1u) {
        if ((present & (1u << corner)) != 0u) {
            share = share + sh_l1_corner_weight(local, corner, scale);
        }
    }
    return share;
}

// Each probe reconstructs from the `present` corners alone, as
// `reconstruct_l1_tile` does: dividing its weight by their share renormalizes
// it, and a probe with none of them drops out.
fn sh_l1_whole_cell_weights(
    resolution: ShWholeCellResolution,
    gi: vec3<u32>,
    gfrac: vec3<f32>,
    sample_world: vec3<f32>,
    geo_normal: vec3<f32>,
    backface_mode: u32,
    use_depth_visibility: bool,
    probe_occlusion_enabled: bool,
    present: u32,
) -> ShNodeWeights {
    let node_span = f32(sh_node_probe_edge(resolution.scale) - 1u);
    var weights = ShNodeWeights(vec4<f32>(0.0), vec4<f32>(0.0));
    for (var c: u32 = 0u; c < 8u; c = c + 1u) {
        let corner_offset = sh_corner_offset(c);
        let idx = sh_corner_index(gi, corner_offset);
        let indirection = sh_probe_indirection(idx);
        var weight = sh_probe_weight(
            idx, corner_offset, gfrac, sample_world, geo_normal, indirection.valid,
            backface_mode, use_depth_visibility, probe_occlusion_enabled,
        );
        let local = sh_l1_local(idx, resolution.scale);
        if (present != SH_NODE_CORNERS_ALL && weight > 0.0) {
            let share = sh_l1_present_share(local, present, resolution.scale);
            weight = select(weight / share, 0.0, share < SH_WEIGHT_EPSILON);
        }
        let fraction = vec3<f32>(local) / node_span;
        weights = sh_node_fold(weights, weight, fraction);
    }
    return weights;
}

// One stored node corner's share of the folded weights, x-fastest order. The
// clamp takes off rounding below zero.
fn sh_node_corner_share(weights: ShNodeWeights, corner: u32) -> f32 {
    let high = sh_corner_offset(corner) != vec3<u32>(0u);
    let plane = select(weights.low - weights.high, weights.high, high.z);
    let edge = select(plane.xy - plane.zw, plane.zw, high.y);
    return max(select(edge.x - edge.y, edge.y, high.x), 0.0);
}

struct ShNodeRead {
    sum: vec3<f32>,
    weight: f32,
    // Stored corners read and found absent (alpha 0), one bit each.
    absent: u32,
}

fn sample_l1_node(
    atlas: texture_2d_array<f32>,
    slot: u32,
    weights: ShNodeWeights,
    dir: vec3<f32>,
) -> ShNodeRead {
    let lookup = sh_tile_lookup(atlas, dir);
    var read = ShNodeRead(vec3<f32>(0.0), 0.0, 0u);
    for (var corner: u32 = 0u; corner < 8u; corner = corner + 1u) {
        let share = sh_node_corner_share(weights, corner);
        if (share <= 0.0) {
            continue;
        }
        let stored = sample_probe_atlas_tile(atlas, slot + corner, lookup);
        if (stored.a <= 0.0) {
            read.absent = read.absent | (1u << corner);
            continue;
        }
        read.sum = read.sum + share * stored.a * max(stored.rgb, vec3<f32>(0.0));
        read.weight = read.weight + share * stored.a;
    }
    return read;
}

fn sh_node_read_resolve(read: ShNodeRead) -> vec3<f32> {
    if (read.weight < SH_WEIGHT_EPSILON) {
        return vec3<f32>(0.0);
    }
    return read.sum / read.weight;
}

// P9's mandatory L1 path, for two reads that share the cell's probe weights.
// Stored corners are read one at a time: holding all eight in an array for a
// per-probe reconstruction spilled to memory and cost most of the forward pass's
// SH time on the Mac.
//
// A node may store absent corners, known only once read. The first round takes
// all eight as present, which is exact when every corner it reads is; a read that
// met an absent one goes again, weighed over the present ones. The two atlases
// can disagree: an uncomposed direct base has no alpha, so its absent corners
// read as present and black, and its first round stands.
fn sample_l1_whole_cell_pair(
    atlas_a: texture_2d_array<f32>,
    atlas_b: texture_2d_array<f32>,
    dir_a: vec3<f32>,
    dir_b: vec3<f32>,
    want_b: bool,
    resolution: ShWholeCellResolution,
    gi: vec3<u32>,
    gfrac: vec3<f32>,
    sample_world: vec3<f32>,
    geo_normal: vec3<f32>,
    backface_mode: u32,
    use_depth_visibility: bool,
    probe_occlusion_enabled: bool,
) -> ShDirPair {
    var present = SH_NODE_CORNERS_ALL;
    var a = ShNodeRead(vec3<f32>(0.0), 0.0, 0u);
    var b = ShNodeRead(vec3<f32>(0.0), 0.0, 0u);
    for (var round: u32 = 0u; round < 2u; round = round + 1u) {
        let weights = sh_l1_whole_cell_weights(
            resolution, gi, gfrac, sample_world, geo_normal, backface_mode,
            use_depth_visibility, probe_occlusion_enabled, present,
        );
        if (round == 0u || a.absent != 0u) {
            a = sample_l1_node(atlas_a, resolution.slot, weights, dir_a);
        }
        if (want_b && (round == 0u || b.absent != 0u)) {
            b = sample_l1_node(atlas_b, resolution.slot, weights, dir_b);
        }
        let absent = a.absent | b.absent;
        if (absent == 0u) {
            break;
        }
        present = SH_NODE_CORNERS_ALL & ~absent;
    }
    return ShDirPair(sh_node_read_resolve(a), sh_node_read_resolve(b));
}

fn sample_sh_indirect_corners_pair(
    gi: vec3<u32>,
    gfrac: vec3<f32>,
    sample_world: vec3<f32>,
    normal_a: vec3<f32>,
    normal_b: vec3<f32>,
    geo_normal: vec3<f32>,
    backface_mode: u32,
    use_depth_visibility: bool,
    probe_occlusion_enabled: bool,
    reconstruct_b: bool,
) -> ShDirPair {
    let whole = sh_whole_cell_resolution(gi);
    if (whole.available && whole.level == 1u) {
        return sample_l1_whole_cell_pair(
            sh_total_atlas, sh_total_atlas, normal_a, normal_b, reconstruct_b,
            whole, gi, gfrac, sample_world, geo_normal, backface_mode,
            use_depth_visibility, probe_occlusion_enabled,
        );
    }
    if (whole.available && whole.level == 2u) {
        let weight_sum = sh_whole_cell_weight_sum(
            gi, gfrac, sample_world, geo_normal, backface_mode,
            use_depth_visibility, probe_occlusion_enabled,
        );
        var result: ShDirPair;
        result.a = vec3<f32>(0.0);
        result.b = vec3<f32>(0.0);
        if (weight_sum >= SH_WEIGHT_EPSILON) {
            result.a = max(sample_probe_atlas_slot(sh_total_atlas, whole.slot, normal_a).rgb, vec3<f32>(0.0));
            if (reconstruct_b) {
                result.b = max(sample_probe_atlas_slot(sh_total_atlas, whole.slot, normal_b).rgb, vec3<f32>(0.0));
            }
        }
        return result;
    }

    var sum_a = vec3<f32>(0.0);
    var sum_b = vec3<f32>(0.0);
    var weight_sum = 0.0;

    for (var c: u32 = 0u; c < 8u; c = c + 1u) {
        let corner_offset = sh_corner_offset(c);
        let idx = sh_corner_index(gi, corner_offset);

        let indirection = sh_probe_indirection(idx);
        let w = sh_probe_weight(
            idx,
            corner_offset,
            gfrac,
            sample_world,
            geo_normal,
            indirection.valid,
            backface_mode,
            use_depth_visibility,
            probe_occlusion_enabled,
        );
        if (w <= 0.0) {
            continue;
        }
        let sample_a = sample_probe_atlas_resolved(sh_total_atlas, idx, indirection, normal_a);
        sum_a = sum_a + w * max(sample_a.rgb, vec3<f32>(0.0));
        if (reconstruct_b) {
            sum_b = sum_b + w * max(
                sample_probe_atlas_resolved(sh_total_atlas, idx, indirection, normal_b).rgb,
                vec3<f32>(0.0),
            );
        }
        weight_sum = weight_sum + w;
    }

    var result: ShDirPair;
    if (weight_sum < SH_WEIGHT_EPSILON) {
        result.a = vec3<f32>(0.0);
        result.b = vec3<f32>(0.0);
        return result;
    }
    result.a = sum_a / weight_sum;
    result.b = sum_b / weight_sum;
    return result;
}

// Shared-weights indirect + direct corner blend. The word supplies validity;
// alpha is read only for L1 stored-corner presence. Returns `.a` = indirect,
// `.b` = direct.
//
// `direct_atlas` is passed as an argument so this helper stays binding-agnostic;
// only the dynamic-entity shaders that declare a direct atlas call it. Chebyshev
// stays ON for the direct term (entities are not static surfaces) and reads the
// shared `sh_depth_moments` (same grid → same moments) used by the indirect path.
fn sample_sh_indirect_direct_corners(
    direct_atlas: texture_2d_array<f32>,
    gi: vec3<u32>,
    gfrac: vec3<f32>,
    sample_world: vec3<f32>,
    shading_normal: vec3<f32>,
    geo_normal: vec3<f32>,
    backface_mode: u32,
    probe_occlusion_enabled: bool,
) -> ShDirPair {
    let whole = sh_whole_cell_resolution(gi);
    if (whole.available && whole.level == 1u) {
        return sample_l1_whole_cell_pair(
            sh_total_atlas, direct_atlas, shading_normal, shading_normal, true,
            whole, gi, gfrac, sample_world, geo_normal, backface_mode,
            true, probe_occlusion_enabled,
        );
    }
    if (whole.available && whole.level == 2u) {
        let weight_sum = sh_whole_cell_weight_sum(
            gi, gfrac, sample_world, geo_normal, backface_mode, true, probe_occlusion_enabled,
        );
        var result: ShDirPair;
        result.a = vec3<f32>(0.0);
        result.b = vec3<f32>(0.0);
        if (weight_sum >= SH_WEIGHT_EPSILON) {
            result.a = max(sample_probe_atlas_slot(sh_total_atlas, whole.slot, shading_normal).rgb, vec3<f32>(0.0));
            result.b = max(sample_probe_atlas_slot(direct_atlas, whole.slot, shading_normal).rgb, vec3<f32>(0.0));
        }
        return result;
    }

    var sum_indirect = vec3<f32>(0.0);
    var sum_direct = vec3<f32>(0.0);
    var weight_sum = 0.0;

    for (var c: u32 = 0u; c < 8u; c = c + 1u) {
        let corner_offset = sh_corner_offset(c);
        let idx = sh_corner_index(gi, corner_offset);

        let indirection = sh_probe_indirection(idx);
        let w = sh_probe_weight(
            idx,
            corner_offset,
            gfrac,
            sample_world,
            geo_normal,
            indirection.valid,
            backface_mode,
            true,
            probe_occlusion_enabled,
        );
        if (w <= 0.0) {
            continue;
        }
        let sample_indirect = sample_probe_atlas_resolved(
            sh_total_atlas, idx, indirection, shading_normal,
        );
        sum_indirect = sum_indirect + w * max(sample_indirect.rgb, vec3<f32>(0.0));
        let sample_direct = sample_probe_atlas_resolved(
            direct_atlas, idx, indirection, shading_normal,
        );
        sum_direct = sum_direct + w * max(sample_direct.rgb, vec3<f32>(0.0));
        weight_sum = weight_sum + w;
    }

    var result: ShDirPair;
    if (weight_sum < SH_WEIGHT_EPSILON) {
        result.a = vec3<f32>(0.0);
        result.b = vec3<f32>(0.0);
        return result;
    }
    result.a = sum_indirect / weight_sum;
    result.b = sum_direct / weight_sum;
    return result;
}

fn sample_sh_indirect_corners_depth_aware(
    gi: vec3<u32>,
    gfrac: vec3<f32>,
    sample_world: vec3<f32>,
    shading_normal: vec3<f32>,
    geo_normal: vec3<f32>,
    backface_mode: u32,
    probe_occlusion_enabled: bool,
) -> vec3<f32> {
    return sample_sh_indirect_corners_pair(
        gi,
        gfrac,
        sample_world,
        shading_normal,
        shading_normal,
        geo_normal,
        backface_mode,
        true,
        probe_occlusion_enabled,
        false,
    ).a;
}

fn sample_sh_indirect_corners_without_depth(
    gi: vec3<u32>,
    gfrac: vec3<f32>,
    shading_normal: vec3<f32>,
    geo_normal: vec3<f32>,
    backface_mode: u32,
) -> vec3<f32> {
    let unused_sample_world = sh_grid.grid_origin + vec3<f32>(gi) * sh_grid.cell_size;
    return sample_sh_indirect_corners_pair(
        gi,
        gfrac,
        unused_sample_world,
        shading_normal,
        shading_normal,
        geo_normal,
        backface_mode,
        false,
        false,
        false,
    ).a;
}

fn sample_sh_indirect_corners_two_without_depth(
    gi: vec3<u32>,
    gfrac: vec3<f32>,
    normal_a: vec3<f32>,
    normal_b: vec3<f32>,
) -> ShDirPair {
    let unused_sample_world = sh_grid.grid_origin + vec3<f32>(gi) * sh_grid.cell_size;
    return sample_sh_indirect_corners_pair(
        gi,
        gfrac,
        unused_sample_world,
        normal_a,
        normal_b,
        normal_a,
        SH_BACKFACE_NONE,
        false,
        false,
        true,
    );
}
