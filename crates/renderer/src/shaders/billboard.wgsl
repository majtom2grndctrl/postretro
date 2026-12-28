// Billboard sprite pass: camera-facing quads for particles and projectile
// bodies, lit at the sprite's centre in the vertex stage by the ambient floor,
// SH ambient, normal-free baked direct scatter and runtime direct light.
// Additive sprites (`vs_main`, `fs_main`) scatter direct light forward, test
// depth and write none. Cutout ones (`vs_cutout`, `fs_cutout`) take it flat, cut
// at half alpha, write depth, and glint per fragment where their collection has
// a NORMAL slot.
//
// A sprite with the pixel look is redrawn on a grid of its own, square to the
// camera and as fine as the world's pixels per metre: its size, turn and fade
// step by whole grid pixels, and its position does not.
//
// See: context/lib/rendering_pipeline.md §7.4

// --- Group 0: camera uniforms (shared with forward pass) ---
// Shares the forward pass's group-0 uniform buffer. The billboard path reads
// `view_proj`, `camera_position`, `light_term_mask`, `light_count`, `time`,
// `indirect_scale`, and the dynamic-direct tail (`direct_scale` / `has_scatter`); the rest are declared
// so the field offsets line up with the Rust `Uniforms` writer (a 4-way byte
// contract: Rust writer + forward.wgsl + billboard.wgsl + wireframe.wgsl).
struct Uniforms {
    view_proj: mat4x4<f32>,
    camera_position: vec3<f32>,
    ambient_floor: f32,
    light_count: u32,
    time: f32,
    light_term_mask: u32,
    indirect_scale: f32,
    sdf_shadow_flags: u32,
    sdf_shadow_mode: u32,
    sdf_force_visibility_one: u32,
    // --- dynamic-direct tail (baked-static-direct-sh Task 6) ---
    // Multiplies the baked direct scatter term (0..1).
    direct_scale: f32,
    // Load-fixed scatter mode: 0 unavailable (no baked direct on billboards),
    // 1 static base, 2 composed animated.
    has_scatter: u32,
    // Bit 0 says a baked DIRECT SH section is present; bits 1..31 carry the
    // raw section-45 AnimatedBakedLights tail count. Not read here.
    has_direct: u32,
    // Dynamic tier, then mover-only animated-baked tail, then promoted static.
    // Billboards read only the dynamic prefix (`light_count`); promoted lights
    // reach them through scatter.
    total_light_count: u32,
    // `spec_shadowmask_flags` in forward.wgsl (offset 124..128), inert
    // here so the shared group-0 Uniforms layout remains 128 bytes.
    _spec_shadowmask_flags_inert: u32,
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;


// --- Group 1: sprite-frame texture array + sampler ---
@group(1) @binding(0) var sprite_texture: texture_2d_array<f32>;
@group(1) @binding(1) var sprite_sampler: sampler;
// Optional sprite-PRM slots. The renderer binds shared neutral D2-array views
// when a collection has no normal map, so the bind-group contract stays fixed.
@group(1) @binding(3) var sprite_specular: texture_2d_array<f32>;
@group(1) @binding(4) var sprite_normal: texture_2d_array<f32>;

// --- Group 2: dynamic lights, spec-only buffer, chunk grid (shared with forward) ---
struct GpuLight {
    position_and_type: vec4<f32>,
    color_and_falloff_model: vec4<f32>,
    direction_and_range: vec4<f32>,
    cone_angles_and_pad: vec4<f32>,
};

@group(2) @binding(0) var<storage, read> lights: array<GpuLight>;
@group(2) @binding(1) var<storage, read> light_influence: array<vec4<f32>>;

struct SpecLight {
    position_and_range: vec4<f32>,
    color_and_pad: vec4<f32>, // xyz = color × intensity, w = sdf flag (>0.5 ⇒ _shadow_type sdf)
    // xyz = normalized aim (spot cone, or a directional light's direction),
    // w = light type (0 point, 1 spot, 2 directional).
    cone_dir_and_type: vec4<f32>,
    // x = cos(inner), y = cos(outer), z = an animated light's descriptor slot
    // plus one, else 0, w = falloff model. Non-spot lights carry 1/-1 in x/y.
    cone_cos: vec4<f32>,
};
@group(2) @binding(2) var<storage, read> spec_lights: array<SpecLight>;

struct ChunkGridInfo {
    grid_origin: vec3<f32>,
    cell_size: f32,
    dims: vec3<u32>,
    has_chunk_grid: u32,
};
@group(2) @binding(3) var<uniform> chunk_grid: ChunkGridInfo;
@group(2) @binding(4) var<storage, read> chunk_offsets: array<vec2<u32>>;
@group(2) @binding(5) var<storage, read> chunk_indices: array<u32>;

// --- Group 3: octahedral irradiance atlas (shared with forward) ---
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
    atlas_tile_rows: u32, // computed Rust-side but not read by this shader — tile placement derives from atlas_tiles_per_row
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

// Each animated light's live colour and brightness, by the slot its `SpecLight`
// names. The vertex stage reads them only to weigh that light's pull on a
// sprite's baked-light direction; its light comes from the composed scatter.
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
@group(3) @binding(11) var<storage, read> anim_descriptors: array<AnimationDescriptor>;
@group(3) @binding(12) var<storage, read> anim_samples: array<f32>;
// Depth moments are consumed by billboard's depth-aware indirect sampler. The
// path deliberately skips backface rejection because sprites have no stable
// geometric surface normal.
@group(3) @binding(14) var sh_depth_moments: texture_3d<u32>;
// Per-direction depth tiles (id 59); a tiled probe's moment G names its tile.
@group(3) @binding(18) var sh_depth_tiles: texture_2d<f32>;
// Normal-free static direct-scatter volume: a billboard's only baked direct.
// Static-only maps bind section 47; animated maps bind the section-48 compose
// result; unavailable maps bind a 1×1×1 dummy that is never read. Vertex-only
// by layout contract. The shared group's direct SH atlas (binding 15) is not
// declared: a billboard never reads it.
@group(3) @binding(17) var billboard_direct_scatter: texture_3d<f32>;

// --- Group 6: sprite instance storage buffer ---
// `render-cpu` `SPRITE_INSTANCE_MEMBERS` states what each member packs.
struct SpriteInstance {
    position_xy: vec2<f32>,
    position_z: f32,
    // Metres across.
    size: f32,
    // Half floats: red and green, then blue and emissive strength.
    color_emissive: vec2<u32>,
    // Half floats: the stretch vector. The last 16 bits are the rotation.
    stretch_rotation: vec2<u32>,
    // Opacity in the low 16 bits, the frame's array layer in the high.
    opacity_frame: u32,
    // Scatter bias, flags and noise seed.
    look: u32,
};
@group(6) @binding(0) var<storage, read> sprites: array<SpriteInstance>;

// --- Per-draw push: the glint and whether the collection has one ---
// A single uniform buffer carrying per-collection draw parameters. Lives in
// group 1 binding 2 so it rides with the sprite sheet bind group; a separate
// group would burn a bind group slot we don't have spare.
struct SpriteDrawParams {
    spec_intensity: f32,
    // The glint's Blinn-Phong exponent.
    spec_exponent: f32,
    // 1.0 where the collection has a NORMAL slot, else 0.0.
    shimmer: f32,
    pad: f32,
};
@group(1) @binding(2) var<uniform> draw_params: SpriteDrawParams;

// The grid of every sprite with the pixel look, one for the whole mod.
struct SpriteGrid {
    pixels_per_meter: f32,
    pad_0: f32,
    pad_1: f32,
    pad_2: f32,
};
@group(1) @binding(5) var<uniform> sprite_grid: SpriteGrid;

// --- Vertex input / output ---

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) world_position: vec3<f32>,
    @location(2) opacity: f32,
    // Ambient floor + SH indirect + baked direct scatter + runtime direct.
    // Every input derives from the sprite centre (`world_position`, the same at
    // all four corners), so interpolation returns the corner value.
    @location(3) lighting: vec3<f32>,
    // Integer texture-array layer; flat interpolation keeps all fragments of a
    // quad on its instance's frame.
    @location(4) @interpolate(flat) frame_idx: u32,
    // Cosine and sine of the art's turn in the camera plane. Flat: a turn must
    // not interpolate across the two triangles.
    @location(5) @interpolate(flat) turn: vec2<f32>,
    // The sprite's colour, and in alpha its emissive strength.
    @location(6) @interpolate(flat) color_emissive: vec4<f32>,
    // The unit direction toward the sprite's baked light, and the light it
    // glints with. Both are zero on a sprite that does not glint.
    @location(7) @interpolate(flat) glint_direction: vec3<f32>,
    @location(8) @interpolate(flat) glint_light: vec3<f32>,
    // Grid pixels right and up of the sprite's position.
    @location(9) grid: vec2<f32>,
    // Whole grid pixels the art is redrawn across and along; zero off the grid.
    @location(10) @interpolate(flat) cells: vec2<f32>,
    // The sprite's own place in the order its pixels leave in, in 16 bits.
    @location(11) @interpolate(flat) noise_seed: u32,
};

// Radians in one step of an instance's packed rotation.
const SPRITE_ROTATION_STEP: f32 = 6.283185307179586 / 65536.0;

// The bit of an instance's `look` that puts the sprite on the pixel grid.
const SPRITE_PIXEL_LOOK: u32 = 0x100u;

// Radians between the angles a sprite on the grid turns through.
const GRID_TURN_STEP: f32 = 6.283185307179586 / 16.0;

// Shaves the rounding of a turn's sine off an extent about to be rounded out to
// whole grid pixels.
const GRID_EXTENT_SLACK: f32 = 1.0e-3;

// Corner lookup table: the vertex shader expands each sprite into two triangles
// (6 vertices), with corners indexed by `lookup[vertex_index % 6]` into a
// 4-corner table (TL=0, TR=1, BL=2, BR=3).
//
// WGSL lacks compile-time `array<u32, 6>(…)` in global const in every version,
// so we use a runtime select chain inside the shader.
fn corner_for_vertex(v: u32) -> u32 {
    // lookup = [0, 1, 2, 2, 1, 3]
    let idx = v % 6u;
    var corner: u32 = 0u;
    if idx == 0u { corner = 0u; }
    else if idx == 1u { corner = 1u; }
    else if idx == 2u { corner = 2u; }
    else if idx == 3u { corner = 2u; }
    else if idx == 4u { corner = 1u; }
    else { corner = 3u; }
    return corner;
}

// Return (offset_x, offset_y, uv_x, uv_y) for a given corner index 0..3.
//   TL = (-1,  1, 0, 0)
//   TR = ( 1,  1, 1, 0)
//   BL = (-1, -1, 0, 1)
//   BR = ( 1, -1, 1, 1)
fn corner_data(c: u32) -> vec4<f32> {
    if c == 0u { return vec4<f32>(-1.0,  1.0, 0.0, 0.0); }
    if c == 1u { return vec4<f32>( 1.0,  1.0, 1.0, 0.0); }
    if c == 2u { return vec4<f32>(-1.0, -1.0, 0.0, 1.0); }
    return vec4<f32>( 1.0, -1.0, 1.0, 1.0);
}

// Recover the view-space right and up vectors from the view-projection matrix.
// The view matrix's basis vectors are row-0 (right) and row-1 (up) of the view
// matrix; with a perspective projection the view_proj's first two rows include
// the x/y projection scales, so we normalize to get unit basis directions.
fn camera_right_up(vp: mat4x4<f32>) -> mat2x3<f32> {
    // view_proj column-major; rows are (vp[0][0], vp[1][0], vp[2][0], vp[3][0]).
    let r = normalize(vec3<f32>(vp[0][0], vp[1][0], vp[2][0]));
    let u = normalize(vec3<f32>(vp[0][1], vp[1][1], vp[2][1]));
    // A planar mirror's view stands on its head, and the main one never does.
    // The world a mirror shows is the right way up, so its sprites are too.
    let upright = select(1.0, -1.0, u.y < 0.0);
    return mat2x3<f32>(r * upright, u * upright);
}

// Mirrors `SPEC_LIGHT_SDF_FLAG` from the CPU-side SpecLight packer.
fn spec_light_is_sdf(sl: SpecLight) -> bool {
    return sl.color_and_pad.w > 0.5;
}

// One corner of a sprite's quad.
struct SpriteCorner {
    // Metres right and up of the sprite's position.
    offset: vec2<f32>,
    uv: vec2<f32>,
    // The rest are as in `VertexOutput`.
    grid: vec2<f32>,
    cells: vec2<f32>,
    turn: vec2<f32>,
};

// Place the corner `cd` (see `corner_data`) of `inst` in the camera plane.
//
// Travel across the view makes a streak: the art's top leads along it, at the
// sprite's position, and its foot trails back by its length. Less than half a
// grid pixel of it, as where the sprite flies at the eye, draws the sprite plain.
fn sprite_corner(
    inst: SpriteInstance,
    cd: vec4<f32>,
    right: vec3<f32>,
    up: vec3<f32>,
) -> SpriteCorner {
    let on_grid = (inst.look & SPRITE_PIXEL_LOOK) != 0u && inst.size > 0.0;
    let stretch = vec3<f32>(
        unpack2x16float(inst.stretch_rotation.x),
        unpack2x16float(inst.stretch_rotation.y & 0xffffu).x,
    );
    let travel = vec2<f32>(dot(stretch, right), dot(stretch, up));
    var trail = length(travel);
    var angle = f32(inst.stretch_rotation.y >> 16u) * SPRITE_ROTATION_STEP;
    if trail * sprite_grid.pixels_per_meter >= 0.5 {
        angle = atan2(-travel.x, travel.y);
    } else {
        trail = 0.0;
    }
    if on_grid {
        angle = round(angle / GRID_TURN_STEP) * GRID_TURN_STEP;
    }
    let turn = vec2<f32>(cos(angle), sin(angle));

    if !on_grid {
        let turned = vec2<f32>(
            cd.x * turn.x - cd.y * turn.y,
            cd.x * turn.y + cd.y * turn.x,
        );
        let behind = vec2<f32>(turn.y, -turn.x) * select(0.0, trail, cd.y < 0.0);
        let offset = turned * (inst.size * 0.5) + behind;
        return SpriteCorner(offset, cd.zw, vec2<f32>(0.0), vec2<f32>(0.0), turn);
    }

    let across = max(round(inst.size * sprite_grid.pixels_per_meter), 1.0);
    let cells = vec2<f32>(across, across + round(trail * sprite_grid.pixels_per_meter));
    // The turned art's extent, out to whole grid pixels. The quad stays square
    // to the camera and the art turns inside it.
    let middle = art_middle(cells, turn);
    let reach = (abs(turn) * cells.x + abs(turn.yx) * cells.y) * 0.5;
    let phase = grid_phase(cells);
    let low = floor(middle - reach + phase + GRID_EXTENT_SLACK) - phase;
    let high = ceil(middle + reach + phase - GRID_EXTENT_SLACK) - phase;
    let grid = vec2<f32>(mix(low.x, high.x, cd.z), mix(high.y, low.y, cd.w));
    return SpriteCorner(
        grid / sprite_grid.pixels_per_meter,
        art_uv(grid, cells, turn),
        grid,
        cells,
        turn,
    );
}

// Where the sprite's position falls in a grid pixel: on a corner where it is an
// even number of them across, else in the middle of one. Its own art at its own
// size then lands one texel to a pixel.
fn grid_phase(cells: vec2<f32>) -> f32 {
    return fract(cells.x * 0.5);
}

// The middle of the art on the grid: the sprite's position, or half its trail
// behind that.
fn art_middle(cells: vec2<f32>, turn: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(turn.y, -turn.x) * ((cells.y - cells.x) * 0.5);
}

// The art's UV at a point of the grid, past 0 or 1 where the art does not reach.
fn art_uv(grid: vec2<f32>, cells: vec2<f32>, turn: vec2<f32>) -> vec2<f32> {
    let from_middle = grid - art_middle(cells, turn);
    let along = vec2<f32>(
        dot(from_middle, turn),
        dot(from_middle, vec2<f32>(turn.y, -turn.x)),
    );
    return vec2<f32>(0.5) + along / cells;
}

@vertex
fn vs_main(@builtin(vertex_index) vidx: u32) -> VertexOutput {
    return sprite_vertex(vidx, false);
}

// How far toward the eye the seeds spread cutout sprites, in depth-buffer units:
// about a centimetre ten metres away.
const DEPTH_SPREAD: f32 = 0.0000076293945;

// Quads square to the camera at one depth tie over their whole overlap. The seed
// settles which shows, for it goes with the particle and its place in the buffer
// does not.
@vertex
fn vs_cutout(@builtin(vertex_index) vidx: u32) -> VertexOutput {
    var out = sprite_vertex(vidx, true);
    out.clip_position.z -=
        f32(out.noise_seed) / 65536.0 * DEPTH_SPREAD * out.clip_position.w;
    return out;
}

fn sprite_vertex(vidx: u32, is_cutout: bool) -> VertexOutput {
    let sprite_index = vidx / 6u;
    let corner = corner_for_vertex(vidx);
    let cd = corner_data(corner);

    let inst = sprites[sprite_index];
    let sprite_pos = vec3<f32>(inst.position_xy, inst.position_z);

    // Camera-facing basis from the view matrix.
    let basis = camera_right_up(uniforms.view_proj);
    let right = basis[0];
    let up = basis[1];

    let placed = sprite_corner(inst, cd, right, up);
    let world_pos = sprite_pos + right * placed.offset.x + up * placed.offset.y;

    // Lighting, at the sprite centre (`sprite_pos`). SH indirect reads the
    // camera-facing normal `N = V`; the direct terms take no normal. Nothing
    // here takes an implicit derivative, which the vertex stage has none of.
    let V = normalize(uniforms.camera_position - sprite_pos);
    let N = V;
    const LIGHT_TERM_AMBIENT_FLOOR: u32 = 0x01u;
    const LIGHT_TERM_BAKED_DIRECT_STATIC: u32 = 0x08u;
    const LIGHT_TERM_BAKED_DIRECT_ANIMATED: u32 = 0x10u;
    const SCATTER_MODE_COMPOSED_ANIMATED: u32 = 2u;
    const LIGHT_TERM_DYNAMIC_DIRECT: u32 = 0x20u;
    const LIGHT_TERM_SPECULAR: u32 = 0x40u;
    let light_terms = uniforms.light_term_mask;
    let use_ambient_floor = (light_terms & LIGHT_TERM_AMBIENT_FLOOR) != 0u;
    let use_baked_direct_static = (light_terms & LIGHT_TERM_BAKED_DIRECT_STATIC) != 0u;
    let use_baked_direct_animated = (light_terms & LIGHT_TERM_BAKED_DIRECT_ANIMATED) != 0u;
    let use_baked_direct_scatter = use_baked_direct_static
        || (uniforms.has_scatter == SCATTER_MODE_COMPOSED_ANIMATED && use_baked_direct_animated);
    let use_dynamic_direct = (light_terms & LIGHT_TERM_DYNAMIC_DIRECT) != 0u;
    let use_specular = (light_terms & LIGHT_TERM_SPECULAR) != 0u;

    let sh_ambient = sample_sh_indirect(sprite_pos, N) * uniforms.indirect_scale;
    // An additive sprite passes light on toward the eye. A cutout one covers, so
    // it takes light flat, and glints where it has a normal map.
    let scatter_bias = f32(inst.look & 0xffu) / 255.0;
    let forward_g = select(scatter_bias * HG_MAX_G, 0.0, is_cutout);
    let glints = is_cutout && use_specular && draw_params.shimmer != 0.0
        && draw_params.spec_intensity > 0.0;

    // Scatter is the only baked direct a billboard reads: the static-light-map
    // transport, normal-free and with no promotion subtraction, so promoted
    // static records never enter the runtime light loop. A level without a
    // usable scatter volume (`has_scatter == 0`) binds a dummy that is never
    // read: its billboards take no baked direct. No scatter holds an
    // SDF-shadowed static light, so none reaches a billboard.
    var direct_scatter = vec3<f32>(0.0);
    if uniforms.has_scatter != 0u {
        if use_baked_direct_scatter {
            direct_scatter = uniforms.direct_scale * sample_billboard_direct_scatter(sprite_pos);
        }
    }
    // The bake says how much light arrives here, the light list only from where,
    // so a sprite the bake leaves dark neither glows nor glints.
    var glint_direction = vec3<f32>(0.0);
    var glint_light = vec3<f32>(0.0);
    if (forward_g > 0.0 || glints) && any(direct_scatter > vec3<f32>(0.0)) {
        let pull = baked_light_pull(
            sprite_pos,
            use_baked_direct_static,
            uniforms.has_scatter == SCATTER_MODE_COMPOSED_ANIMATED && use_baked_direct_animated,
        );
        let agreement = length(pull);
        if agreement > BAKED_PULL_FLOOR {
            let toward_light = pull / agreement;
            if glints {
                glint_direction = toward_light;
                glint_light = direct_scatter * agreement;
            }
            direct_scatter = direct_scatter
                * mix(1.0, forward_scatter(toward_light, V, forward_g), agreement);
        }
    }
    let sh_lighting = sh_ambient + direct_scatter;

    // Runtime direct, over the dynamic prefix only. Scatter's baked transport
    // already carries every promoted static and animated light at full weight,
    // so their appended runtime records never enter this loop.
    var dynamic_diffuse = vec3<f32>(0.0);
    if use_dynamic_direct {
        for (var i: u32 = 0u; i < uniforms.light_count; i = i + 1u) {
            dynamic_diffuse = dynamic_diffuse
                + billboard_direct_light(i, sprite_pos, V, forward_g);
        }
    }

    // The ambient floor is a constant additive fill mirroring forward.wgsl's
    // `total_light = vec3(ambient_floor) + ...` (rendering_pipeline.md §4). The
    // fragment multiplies this by sprite albedo·opacity·alpha, so the floor
    // lifts only lit sprite texels — it adds no full-screen haze.
    let ambient_floor = select(0.0, uniforms.ambient_floor, use_ambient_floor);
    let lighting = vec3<f32>(ambient_floor) + sh_lighting + dynamic_diffuse;

    var out: VertexOutput;
    out.clip_position = uniforms.view_proj * vec4<f32>(world_pos, 1.0);
    // Each frame is one texture-array layer, so the UV spans its own art.
    out.uv = placed.uv;
    out.world_position = sprite_pos;
    out.opacity = f32(inst.opacity_frame & 0xffffu) / 65535.0;
    out.lighting = lighting;
    out.frame_idx = inst.opacity_frame >> 16u;
    out.turn = placed.turn;
    out.color_emissive = vec4<f32>(
        unpack2x16float(inst.color_emissive.x),
        unpack2x16float(inst.color_emissive.y),
    );
    out.glint_direction = glint_direction;
    out.glint_light = glint_light;
    out.grid = placed.grid;
    out.cells = placed.cells;
    out.noise_seed = inst.look >> 16u;
    return out;
}

// --- Lighting helpers ---

// How much more light a sprite passes on toward the eye than a flat one would,
// from a light in direction `L`: fog's phase over its value at no bias. Largest
// looking at the light through the sprite, below 1 with the light behind the
// eye, and exactly 1 at `g` = 0.
fn forward_scatter(L: vec3<f32>, V: vec3<f32>, g: f32) -> f32 {
    if g <= 0.0 {
        return 1.0;
    }
    let cos_theta = dot(L, -V);
    return hg_phase(cos_theta, g) / hg_phase(cos_theta, 0.0);
}

// The shortest pull that still names a direction.
const BAKED_PULL_FLOOR: f32 = 1.0e-3;

// Which way a sprite's baked light comes from, as a vector as long as its
// lights agree: 1 where they all lie one way, 0 where the list names none.
//
// Every light of the sprite's chunk that scatter holds pulls toward itself by
// what it would add unblocked, an animated one at its live brightness, so one
// that is dark pulls nothing. The list knows no walls: a blocked light pulls
// too. Lights on opposite sides cancel and shorten the vector, and the caller
// lights the sprite flat by what is missing rather than pick a side.
fn baked_light_pull(sprite_pos: vec3<f32>, count_static: bool, count_animated: bool) -> vec3<f32> {
    if chunk_grid.has_chunk_grid == 0u {
        return vec3<f32>(0.0);
    }
    let local = sprite_pos - chunk_grid.grid_origin;
    let cell = vec3<i32>(floor(local / max(chunk_grid.cell_size, 1.0e-6)));
    if any(cell < vec3<i32>(0)) || any(cell >= vec3<i32>(chunk_grid.dims)) {
        return vec3<f32>(0.0);
    }
    let chunk = u32(cell.z) * chunk_grid.dims.x * chunk_grid.dims.y
        + u32(cell.y) * chunk_grid.dims.x
        + u32(cell.x);
    let span = chunk_offsets[chunk];

    var pull = vec3<f32>(0.0);
    var total = 0.0;
    for (var j: u32 = 0u; j < span.y; j = j + 1u) {
        let sl = spec_lights[chunk_indices[span.x + j]];
        if spec_light_is_sdf(sl) {
            continue;
        }
        var color = sl.color_and_pad.xyz;
        let slot_plus_one = u32(round(sl.cone_cos.z));
        if slot_plus_one == 0u {
            if !count_static {
                continue;
            }
        } else {
            let slot = slot_plus_one - 1u;
            if !count_animated || !fluid_reflection_light_present(slot) {
                continue;
            }
            color = fluid_reflection_light_value(slot);
        }

        let light_type = u32(round(sl.cone_dir_and_type.w));
        var L = -sl.cone_dir_and_type.xyz;
        var attenuation = 1.0;
        // A directional light (2) shines one way from everywhere.
        if light_type != 2u {
            let to_light = sl.position_and_range.xyz - sprite_pos;
            let dist = length(to_light);
            let range = sl.position_and_range.w;
            L = to_light / max(dist, 0.0001);
            // The bake's own falloff.
            attenuation = select(
                1.0,
                light_eval_falloff(dist, range, u32(round(sl.cone_cos.w))),
                range > 0.0,
            );
            if light_type == 1u {
                attenuation = attenuation * cone_attenuation_cos(
                    L,
                    sl.cone_dir_and_type.xyz,
                    sl.cone_cos.x,
                    sl.cone_cos.y,
                );
            }
        }
        // Summed over channels, so a light's hue does not sway its pull.
        let weight = dot(max(color, vec3<f32>(0.0)), vec3<f32>(1.0)) * attenuation;
        pull = pull + L * weight;
        total = total + weight;
    }
    if total <= 0.0 {
        return vec3<f32>(0.0);
    }
    return pull / total;
}

// Crisp texel snapping (copy of forward.wgsl `sample_post_retro`). Converts UV
// to texel space, snaps toward the nearest texel center, and antialiases only
// the seam between texels across the footprint's own width, taken from the passed
// derivatives so any control flow may call it. Samples through the hardware
// linear sampler via `textureSampleGrad`, passing the ORIGINAL (unwarped)
// derivatives so mip/aniso footprint selection tracks the true screen-space
// pixel footprint. `textureDimensions` on the array returns the
// width and height of one layer, which are the selected frame's true texel
// dimensions.
fn sample_post_retro(tex: texture_2d_array<f32>, samp: sampler, uv: vec2<f32>, layer: u32,
                     ddx: vec2<f32>, ddy: vec2<f32>) -> vec4<f32> {
    let dims = vec2<f32>(textureDimensions(tex, 0));
    let uv_tex = uv * dims;
    let seam = floor(uv_tex + 0.5);
    // Floor the seam-width divisor: a fragment with constant UV (edge-on face or
    // vanishing derivatives) gives a zero width; clamp() does not sanitize the
    // resulting NaN/Inf reliably in WGSL.
    let seam_width = max((abs(ddx) + abs(ddy)) * dims, vec2<f32>(1.0e-6));
    let aa = clamp((uv_tex - seam) / seam_width, vec2(-0.5), vec2(0.5));
    let uv_recon = (seam + aa) / dims;
    // Pass the ORIGINAL derivatives, not derivatives of `uv_recon`. The warp
    // only shifts the sample point; mip selection and the aniso footprint must
    // track the true screen-space pixel footprint. Derivatives of the warped UV
    // collapse the footprint at seams and break mip/aniso selection.
    return textureSampleGrad(tex, samp, uv_recon, i32(layer), ddx, ddy);
}

// One runtime light on a sprite: influence, range and cone rejection, and no
// Lambert cosine. A sprite has no surface normal to face a light with.
fn billboard_direct_light(
    light_idx: u32,
    sprite_pos: vec3<f32>,
    V: vec3<f32>,
    forward_g: f32,
) -> vec3<f32> {
    let influence = light_influence[light_idx];
    let inf_radius = influence.w;
    if inf_radius <= 1.0e30 {
        let dd = sprite_pos - influence.xyz;
        if dot(dd, dd) > inf_radius * inf_radius {
            return vec3<f32>(0.0);
        }
    }

    let light = lights[light_idx];
    let light_type = bitcast<u32>(light.position_and_type.w);
    let falloff_model = bitcast<u32>(light.color_and_falloff_model.w);
    let to_light = light.position_and_type.xyz - sprite_pos;
    let dist = length(to_light);
    var L = to_light / max(dist, 0.0001);
    var attenuation: f32;
    switch light_type {
        case 0u: {
            attenuation = falloff(dist, light.direction_and_range.w, falloff_model);
        }
        case 1u: {
            let dist_falloff = falloff(dist, light.direction_and_range.w, falloff_model);
            let cone = cone_attenuation(
                L,
                light.direction_and_range.xyz,
                light.cone_angles_and_pad.x,
                light.cone_angles_and_pad.y,
            );
            attenuation = dist_falloff * cone;
        }
        default: {
            // A directional light shines one way from everywhere.
            let aim = light.direction_and_range.xyz;
            L = -aim / max(length(aim), 0.0001);
            attenuation = 1.0;
        }
    }
    return light.color_and_falloff_model.xyz * attenuation * forward_scatter(L, V, forward_g);
}

fn falloff(distance: f32, range: f32, model: u32) -> f32 {
    let r = max(range, 0.001);
    switch model {
        case 0u: { return max(1.0 - distance / r, 0.0); }
        case 1u: { return (1.0 / max(distance, 0.001)) * max(1.0 - distance / r, 0.0); }
        case 2u: {
            let d2 = max(distance * distance, 0.001);
            return (1.0 / d2) * max(1.0 - distance / r, 0.0);
        }
        default: { return 0.0; }
    }
}

fn cone_attenuation(L: vec3<f32>, aim: vec3<f32>, inner_angle: f32, outer_angle: f32) -> f32 {
    let cos_angle = dot(-L, aim);
    let cos_inner = cos(inner_angle);
    let cos_outer = cos(outer_angle);
    return smoothstep(cos_outer, cos_inner, cos_angle);
}

// A spot's cone falloff from the cosines its `SpecLight` packs.
fn cone_attenuation_cos(L: vec3<f32>, aim: vec3<f32>, cos_inner: f32, cos_outer: f32) -> f32 {
    let cos_angle = dot(-L, aim);
    return smoothstep(cos_outer, cos_inner, cos_angle);
}

// The depth-aware octahedral irradiance sampler lives in `sh_sample.wgsl`,
// concatenated after this source at pipeline-build time (render/smoke/pass.rs
// `BILLBOARD_SHADER_SOURCE`). Billboard passes `SH_BACKFACE_NONE`: a
// camera-facing sprite has no real surface normal, so validity excludes invalid
// probes and depth visibility attenuates occluded probes; backface rejection
// does not apply.

// Derive the raw grid index / sub-cell fraction and defer the depth-aware
// 8-corner blend to the shared helper. `gi`/`gfrac` clamp the low side to the
// grid origin; the helper owns high-side edge clamping per corner. Billboard
// uses camera-forward (`N = V`) as its normal; with `SH_BACKFACE_NONE`
// the geo-normal arg is unused, so the shading normal fills both slots.
fn sample_sh_indirect(world_pos: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    if sh_grid.has_sh_volume == 0u {
        return vec3<f32>(0.0);
    }
    let cell_coord = (world_pos - sh_grid.grid_origin) /
        max(sh_grid.cell_size, vec3<f32>(1.0e-6));
    // Clamp before deriving the fraction so a sample below the grid origin
    // resolves to clamp-to-edge instead of biasing the blend toward the interior.
    let clamped = max(cell_coord, vec3<f32>(0.0));
    let gi = vec3<u32>(floor(clamped));
    let gfrac = fract(clamped);

    return sample_sh_indirect_corners_depth_aware(
        gi,
        gfrac,
        world_pos,
        normal,
        normal,
        SH_BACKFACE_NONE,
        sh_grid.probe_occlusion != 0u,
    );
}

// Normal-free direct scatter follows the same depth-aware, word-validity-weighted
// 8-corner convention as SH. Its own alpha remains radiance payload; no sprite
// normal is ever supplied or reconstructed.
fn sample_billboard_direct_scatter(world_pos: vec3<f32>) -> vec3<f32> {
    if sh_grid.has_sh_volume == 0u {
        return vec3<f32>(0.0);
    }
    let cell_coord = (world_pos - sh_grid.grid_origin) /
        max(sh_grid.cell_size, vec3<f32>(1.0e-6));
    let clamped = max(cell_coord, vec3<f32>(0.0));
    let gi = vec3<u32>(floor(clamped));
    let gfrac = fract(clamped);
    var sum = vec3<f32>(0.0);
    var weight_sum = 0.0;
    for (var c: u32 = 0u; c < 8u; c = c + 1u) {
        let corner = sh_corner_offset(c);
        let idx = sh_corner_index(gi, corner);
        let sample = textureLoad(billboard_direct_scatter, idx, 0);
        let is_valid = sh_probe_indirection(idx).valid;
        let weight = sh_probe_weight(
            idx,
            corner,
            gfrac,
            world_pos,
            vec3<f32>(0.0),
            is_valid,
            SH_BACKFACE_NONE,
            true,
            sh_grid.probe_occlusion != 0u,
        );
        sum = sum + weight * max(sample.rgb, vec3<f32>(0.0));
        weight_sum = weight_sum + weight;
    }
    if (weight_sum < SH_WEIGHT_EPSILON) {
        return vec3<f32>(0.0);
    }
    return sum / weight_sum;
}

// A point of the art, and the step from it to its neighbours', which picks the
// mip.
struct ArtPoint {
    uv: vec2<f32>,
    ddx: vec2<f32>,
    ddy: vec2<f32>,
};

fn is_on_art(uv: vec2<f32>) -> bool {
    return all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0));
}

fn is_on_grid(in: VertexOutput) -> bool {
    return in.cells.x > 0.0;
}

// Whether the screen can show the sprite's grid pixels, the fragment being
// `footprint` of them wide. Ones smaller than it would flicker as the sprite
// moves, so there the art is read as off the grid, at its stepped size and turn.
fn shows_grid(in: VertexOutput, footprint: vec2<f32>) -> bool {
    return is_on_grid(in) && max(footprint.x, footprint.y) <= 1.0;
}

// Texels of the art under one grid pixel, each way.
fn texels_a_cell(in: VertexOutput) -> vec2<f32> {
    return vec2<f32>(textureDimensions(sprite_texture, 0)) / in.cells;
}

// The one point of the art grid pixel `cell` shows: under its middle, in the mip
// nearest its size.
fn cell_art_point(in: VertexOutput, cell: vec2<f32>) -> ArtPoint {
    let texels = texels_a_cell(in);
    let spacing = exp2(round(log2(max(max(texels.x, texels.y), 1.0))))
        / vec2<f32>(textureDimensions(sprite_texture, 0));
    let middle = cell + vec2<f32>(0.5 - grid_phase(in.cells));
    return ArtPoint(
        art_uv(middle, in.cells, in.turn),
        vec2<f32>(spacing.x, 0.0),
        vec2<f32>(0.0, spacing.y),
    );
}

// Whether a sprite at `opacity` still draws its pixel `cell`. Each pixel has a
// fixed place in the order they leave in, so a falling opacity only takes pixels
// away, and those left lie evenly spread at any share. The seed starts each
// sprite's order elsewhere.
fn pixel_stays(cell: vec2<i32>, seed: u32, opacity: f32) -> bool {
    // The R2 low-discrepancy lattice, its two steps as shares of 2^32.
    let steps = bitcast<vec2<u32>>(cell) * vec2<u32>(3242174889u, 2447445414u);
    let place = (steps.x + steps.y + (seed << 16u)) >> 8u;
    return f32(place) < opacity * 16777216.0;
}

// Additive sprites.
@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    // Every derivative is taken here, in uniform control flow.
    let point = ArtPoint(in.uv, dpdx(in.uv), dpdy(in.uv));
    let footprint = fwidth(in.grid);
    if shows_grid(in, footprint) {
        return additive_cells(in, footprint);
    }
    if is_on_grid(in) && !is_on_art(in.uv) {
        return vec4<f32>(0.0);
    }
    let albedo = sprite_albedo(in, point);
    let alpha = albedo.a;
    let lit_rgb = albedo.rgb * in.lighting * in.opacity;
    // Emissive is self-only: it intentionally does not use LightTermMask.
    let emissive_rgb = albedo.rgb * in.color_emissive.a * in.opacity;
    // Alpha channel is used as the additive blend factor; driver expects
    // straight color. The pipeline's blend state is set to additive
    // (src=ONE, dst=ONE) so the alpha here is not consumed for blending.
    return vec4<f32>((lit_rgb + emissive_rgb) * alpha, alpha * in.opacity);
}

// The grid pixels under an additive fragment, each by its share of it, so their
// edges hold still as the sprite moves. The footprint is at most one of them
// wide, so it meets at most two each way. One still drawn adds all its light:
// opacity is the share of them that are.
fn additive_cells(in: VertexOutput, footprint: vec2<f32>) -> vec4<f32> {
    let low = in.grid + vec2<f32>(grid_phase(in.cells)) - footprint * 0.5;
    let first = floor(low);
    let in_next = clamp(
        (low + footprint - first - vec2<f32>(1.0)) / max(footprint, vec2<f32>(1.0e-6)),
        vec2<f32>(0.0),
        vec2<f32>(1.0),
    );
    var sum = vec4<f32>(0.0);
    for (var i: u32 = 0u; i < 4u; i = i + 1u) {
        let next = vec2<f32>(f32(i & 1u), f32(i >> 1u));
        let shares = mix(vec2<f32>(1.0) - in_next, in_next, next);
        let share = shares.x * shares.y;
        let cell = first + next;
        if share <= 0.0 || !pixel_stays(vec2<i32>(cell), in.noise_seed, in.opacity) {
            continue;
        }
        let point = cell_art_point(in, cell);
        if !is_on_art(point.uv) {
            continue;
        }
        let albedo = sprite_albedo(in, point);
        sum = sum + vec4<f32>(albedo.rgb * albedo.a, albedo.a) * share;
    }
    return vec4<f32>(sum.rgb * (in.lighting + vec3<f32>(in.color_emissive.a)), sum.a);
}

// Cutout sprites: the art's covering half, opaque.
const SPRITE_CUT_ALPHA: f32 = 0.5;

struct CutoutColour {
    // The sprite with its highlight left out.
    base: vec3<f32>,
    highlight: vec3<f32>,
};

struct ArtTexel {
    index: vec2<i32>,
    level: i32,
};

// The art's one texel at a point, of the mip nearest the point's own step.
fn art_texel(point: ArtPoint) -> ArtTexel {
    let dims = vec2<f32>(textureDimensions(sprite_texture, 0));
    let texels_a_step = max(length(point.ddx * dims), length(point.ddy * dims));
    let last_level = i32(textureNumLevels(sprite_texture)) - 1;
    let level = min(i32(round(log2(max(texels_a_step, 1.0)))), last_level);
    let size = vec2<i32>(textureDimensions(sprite_texture, level));
    let index = clamp(
        vec2<i32>(floor(point.uv * vec2<f32>(size))),
        vec2<i32>(0),
        size - vec2<i32>(1),
    );
    return ArtTexel(index, level);
}

// The cutout's colour at a fragment, discarded where the sprite does not cover
// it. Opacity is the share of its pixels drawn: the grid's, or off the grid the
// art's own texels. Of grid pixels too small to show, the one under the
// fragment's middle speaks for the rest.
fn cutout_colour(in: VertexOutput) -> CutoutColour {
    // Every derivative is taken here, in uniform control flow.
    var point = ArtPoint(in.uv, dpdx(in.uv), dpdy(in.uv));
    let footprint = fwidth(in.grid);
    let cell = floor(in.grid + vec2<f32>(grid_phase(in.cells)));
    var is_enlarged = false;
    if shows_grid(in, footprint) {
        point = cell_art_point(in, cell);
        let texels = texels_a_cell(in);
        is_enlarged = max(texels.x, texels.y) <= 1.0 && min(texels.x, texels.y) < 1.0;
    }
    if is_on_grid(in) && !is_on_art(point.uv) {
        discard;
    }

    let art = sprite_albedo(in, point);
    let texel = art_texel(point);
    // One texel and not a filtered sample: each mip holds the art's share of
    // texels over the cut (`sprite_mips` in the level format), and between
    // scattered ones a filtered alpha falls short of it. Art redrawn larger than
    // itself is filtered, so its outline gains the grid's pixels.
    var alpha = art.a;
    if !is_enlarged {
        alpha = textureLoad(sprite_texture, texel.index, i32(in.frame_idx), texel.level).a;
    }
    let pixel = select(texel.index, vec2<i32>(cell), is_on_grid(in));
    if alpha < SPRITE_CUT_ALPHA || !pixel_stays(pixel, in.noise_seed, in.opacity) {
        discard;
    }
    let base = art.rgb * (in.lighting + vec3<f32>(in.color_emissive.a));
    return CutoutColour(base, art.rgb * sprite_glint(in, point));
}

@fragment
fn fs_cutout(in: VertexOutput) -> @location(0) vec4<f32> {
    let colour = cutout_colour(in);
    return vec4<f32>(colour.base + colour.highlight, 1.0);
}

struct CutoutOutputs {
    @location(0) colour: vec4<f32>,
    @location(1) highlight_free: vec4<f32>,
};

// On a frame that runs the glossy floor layer, which reflects the
// highlight-free colour.
@fragment
fn fs_cutout_highlight_free(in: VertexOutput) -> CutoutOutputs {
    let colour = cutout_colour(in);
    return CutoutOutputs(
        vec4<f32>(colour.base + colour.highlight, 1.0),
        vec4<f32>(colour.base, 1.0),
    );
}

// The art at a point, in the sprite's own colour, and its alpha there.
fn sprite_albedo(in: VertexOutput, point: ArtPoint) -> vec4<f32> {
    let art = sample_post_retro(
        sprite_texture,
        sprite_sampler,
        point.uv,
        in.frame_idx,
        point.ddx,
        point.ddy,
    );
    return vec4<f32>(art.rgb * in.color_emissive.rgb, art.a);
}

// The light a cutout sprite's normal map turns toward the eye, zero where its
// collection has none. `glint_light` carries the bake's brightness and every
// term gate, so no light record is read here.
fn sprite_glint(in: VertexOutput, point: ArtPoint) -> vec3<f32> {
    if draw_params.shimmer == 0.0 {
        return vec3<f32>(0.0);
    }
    let normal_sample = sample_post_retro(
        sprite_normal,
        sprite_sampler,
        point.uv,
        in.frame_idx,
        point.ddx,
        point.ddy,
    );
    // Inline BC5 decode: reconstruct tangent-space +Z from RG. Do not use the
    // world material helper because its 2D sampler/input contract does not
    // apply to sprite D2-array layers.
    let tangent_xy = normal_sample.rg * 2.0 - vec2<f32>(1.0);
    let tangent_z = sqrt(max(1.0 - dot(tangent_xy, tangent_xy), 0.0));
    let tangent_normal = normalize(vec3<f32>(tangent_xy, tangent_z));

    // Billboards have no authored tangent basis. Rebuild the camera-facing
    // basis and rotate it with the sprite so its glint spins with the quad.
    // `world_position` intentionally remains the sprite centre.
    let camera_basis = camera_right_up(uniforms.view_proj);
    let right = camera_basis[0] * in.turn.x + camera_basis[1] * in.turn.y;
    let up = -camera_basis[0] * in.turn.y + camera_basis[1] * in.turn.x;
    let V = normalize(uniforms.camera_position - in.world_position);
    let N = normalize(
        right * tangent_normal.x + up * tangent_normal.y + V * tangent_normal.z,
    );
    let spec_mask = sample_post_retro(
        sprite_specular,
        sprite_sampler,
        point.uv,
        in.frame_idx,
        point.ddx,
        point.ddy,
    ).r;

    // A light straight behind the sprite has no half vector, and no glint.
    let half_vector = in.glint_direction + V;
    let H = half_vector / max(length(half_vector), 0.0001);
    let lobe = pow(max(dot(N, H), 0.0), draw_params.spec_exponent);
    return in.glint_light * lobe * max(draw_params.spec_intensity, 0.0) * spec_mask;
}
