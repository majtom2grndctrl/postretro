//! The lightmap and shadowmask pools of a level that does not stream them, the
//! block table either way, and the animated lightmap, which never streams.

use super::LevelLoad;
use crate::animated_lightmap_atlas::{
    ANIMATED_BLOCK_TABLE_UNIFORM_BYTES, animated_atlas_byte_estimate,
};
use crate::lightmap::{LIGHTMAP_POOL_LAYER_EDGE, LightmapBlockIndex};
use crate::lightmap_pool::{PerPool, PoolDemand, all_resident_pool_bytes, pool_layer_bytes};
use crate::shadowmask_atlas::ShadowmaskBlockIndex;

/// One block's entry in the forward shader's block table.
pub const LIGHTMAP_BLOCK_TABLE_ENTRY_BYTES: u64 = 32;

/// Side of the square of texels one compose workgroup writes.
const COMPOSE_TILE_EDGE: u32 = 8;
/// Workgroups along a compose dispatch's row: the device floor, which the
/// engine never raises.
const COMPOSE_ROW_TILES: u64 = 65_535;
const COMPOSE_TILE_BYTES: u64 = 16;
const CHUNK_RECT_BYTES: u64 = 20;
const OFFSET_COUNT_BYTES: u64 = 8;
const TEXEL_LIGHT_BYTES: u64 = 12;

#[derive(Debug, Clone, Copy)]
pub struct LightmapLoad<'a> {
    pub lightmap: &'a LightmapBlockIndex,
    pub shadowmask: Option<&'a ShadowmaskBlockIndex>,
    /// The pools are window pools, priced by [`crate::pool_window_cost`]. The
    /// runtime streams a level that has blocks, usable portals and id 51.
    pub streamed: bool,
}

impl LightmapLoad<'_> {
    pub(super) fn lightmap_bytes(&self) -> u64 {
        let blocks = self.lightmap.records.len() as u64;
        if blocks == 0 {
            return 0;
        }
        // Entry 0 is "no lightmap".
        (blocks + 1) * LIGHTMAP_BLOCK_TABLE_ENTRY_BYTES + self.whole_pools().lightmap
    }

    pub(super) fn shadowmask_bytes(&self) -> u64 {
        self.whole_pools().mask
    }

    fn whole_pools(&self) -> PerPool<u64> {
        if self.streamed {
            return PerPool::default();
        }
        // The runtime refuses a pool it cannot place or format, and binds
        // neutral stand-ins.
        PoolDemand::of_indices(self.lightmap, self.shadowmask)
            .all_resident(LIGHTMAP_POOL_LAYER_EDGE)
            .zip(pool_layer_bytes(&self.lightmap.header))
            .map(|(layers, layer_bytes)| {
                PerPool::from_fn(|kind| all_resident_pool_bytes(layers[kind], layer_bytes[kind]))
            })
            .unwrap_or_default()
    }
}

/// The block table the forward pass binds at its full size on every level, and
/// what the level composes.
pub(super) fn animated_bytes(level: &LevelLoad<'_>) -> u64 {
    u64::from(ANIMATED_BLOCK_TABLE_UNIFORM_BYTES) + compose_bytes(level)
}

/// Both compose-target atlases and the compose's inputs. A level composes
/// nothing with no chunk, no baked weight, or no static block to place its
/// texels against.
fn compose_bytes(level: &LevelLoad<'_>) -> u64 {
    let has_blocks = level
        .lightmap
        .is_some_and(|load| !load.lightmap.records.is_empty());
    let Some(section) = level.animated_lightmap.filter(|section| {
        has_blocks
            && section.compact_layers > 0
            && !section.chunk_rects.is_empty()
            && !section.texel_lights.is_empty()
    }) else {
        return 0;
    };
    let tiles: u64 = section
        .chunk_rects
        .iter()
        .map(|rect| {
            u64::from(rect.width.div_ceil(COMPOSE_TILE_EDGE))
                * u64::from(rect.height.div_ceil(COMPOSE_TILE_EDGE))
        })
        .sum();
    // Each row of a frame's dispatch grid pads by at most one tile.
    let tile_slots = tiles + tiles.div_ceil(COMPOSE_ROW_TILES).max(1);
    animated_atlas_byte_estimate(section.page_size, section.page_size, section.compact_layers)
        + section.chunk_rects.len() as u64 * CHUNK_RECT_BYTES
        + section.offset_counts.len() as u64 * OFFSET_COUNT_BYTES
        + section.texel_lights.len() as u64 * TEXEL_LIGHT_BYTES
        + tile_slots * COMPOSE_TILE_BYTES
}
