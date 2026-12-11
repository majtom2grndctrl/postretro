// The world pool's 2×2 tile placement: which layer and quarter a slot's tiles take at every mip, and the snapped tap that reads the same texels wherever a probe sits.
// See: context/lib/resource_management.md §5.3 · context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency), §7.3a (Glossy world faces)

use glam::Vec2;
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_MIN_MIP_DIMENSION, ReflectionProbeClass, WORLD_PROBE_TILES_PER_LAYER,
    probe_pool_layers, reflection_probe_colour_mip_dimension,
};

/// World slots per array layer: a 2×2 grid of tiles.
pub const WORLD_SLOTS_PER_LAYER: u32 = WORLD_PROBE_TILES_PER_LAYER as u32;

/// Subdivisions per texel a world tap's tile-local position snaps to, as the
/// lightmap pool's block-local texel does. A snapped position plus a whole
/// texel offset is exact in f32, so a tile reads bit-identical texels and
/// weights at every slot of a power-of-two layer: every compiled tile edge
/// is a power of two.
pub const PROBE_TAP_SNAP: f32 = 256.0;

/// The array layer holding world `slot`'s tiles.
pub fn world_slot_layer(slot: u32) -> u32 {
    slot / WORLD_SLOTS_PER_LAYER
}

/// World `slot`'s place in its layer's 2×2 grid, `[column, row]`: places in
/// slot order, row-major.
pub fn world_slot_position(slot: u32) -> [u32; 2] {
    let place = slot % WORLD_SLOTS_PER_LAYER;
    [place % 2, place / 2]
}

/// The texel origin of world `slot`'s tile in its layer at a mip whose tile
/// edge is `edge` (border included): each mip of the layer holds the 2×2
/// grid at that mip's own tile size.
pub fn world_slot_origin(slot: u32, edge: u32) -> [u32; 2] {
    world_slot_position(slot).map(|cell| cell * edge)
}

/// A world layer's edge at a mip whose tile edge is `edge`.
pub fn world_layer_edge(edge: u32) -> u32 {
    2 * edge
}

/// Layers a world pool of `slots` slots takes: the level format's count,
/// the one the Build Summary's pool bytes are measured over.
pub fn world_pool_layers(slots: usize) -> u32 {
    probe_pool_layers(ReflectionProbeClass::World, slots) as u32
}

/// Whether every one of `mip_count` mips of a `tile_edge` world tile lands
/// on whole 4×4 blocks in the 2×2 layout: each mip's tile edge is at least
/// one block and a multiple of one, so every quarter starts on a block
/// boundary and the layer's mips are whole blocks too.
pub fn world_tiles_block_aligned(tile_edge: u32, mip_count: u32) -> bool {
    mip_count > 0
        && (0..mip_count).all(|mip| {
            let edge = reflection_probe_colour_mip_dimension(tile_edge, mip);
            edge >= REFLECTION_PROBE_MIN_MIP_DIMENSION
                && edge.is_multiple_of(REFLECTION_PROBE_MIN_MIP_DIMENSION)
        })
}

/// A tap's tile-local texel position for tile UV `uv` at tile edge `edge`,
/// snapped to 1/[`PROBE_TAP_SNAP`] texel (round half up, as WGSL's
/// `floor(x + 0.5)`). Mirrors `glossy_overlay.wgsl`'s `glossy_probe_slot_uv`.
pub fn snapped_tile_texel(uv: Vec2, edge: u32) -> Vec2 {
    (uv * edge as f32 * PROBE_TAP_SNAP + Vec2::splat(0.5)).floor() / PROBE_TAP_SNAP
}

/// World `slot`'s layer UV for tile UV `uv` at a mip whose tile edge is
/// `edge`: the snapped tile-local texel moved by the slot's whole-texel
/// origin, over the layer edge. A tile UV inside the tile's bordered rect
/// keeps every bilinear tap inside it, so no tap reads a neighbouring slot.
/// Mirrors `glossy_overlay.wgsl`'s `glossy_probe_slot_uv`.
pub fn world_slot_uv(uv: Vec2, edge: u32, slot: u32) -> Vec2 {
    let origin = Vec2::from(world_slot_origin(slot, edge).map(|texel| texel as f32));
    (snapped_tile_texel(uv, edge) + origin) / world_layer_edge(edge) as f32
}
