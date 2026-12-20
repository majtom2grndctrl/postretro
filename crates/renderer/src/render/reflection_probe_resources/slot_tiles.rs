// Where a slot's record goes in a class's arrays and table: each stored mip's region, the distance tile's, and the row's offset.
// See: context/lib/resource_management.md §5.3 · context/lib/rendering_pipeline.md §7.3a

use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
use postretro_level_format::reflection_probes::{
    ReflectionProbeClass, reflection_probe_colour_chain_bytes,
    reflection_probe_colour_mip_dimension, reflection_probe_tile_bytes,
};
use postretro_render_cpu::fluid_surface::reflection::{
    FLUID_PROBE_STRIDE, FLUID_PROBE_TABLE_HEADER_BYTES,
};
use postretro_render_cpu::reflection_probe_pool::{world_slot_layer, world_slot_origin};

/// The layout every slot of a pool shares: its class's placement, tile edge
/// and colour mips, and the section's colour format.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SlotLayout {
    pub(crate) class: ReflectionProbeClass,
    pub(crate) tile_dimension: u32,
    pub(crate) colour_mip_count: u32,
    pub(crate) atlas_format: u32,
}

/// Which of a pool's arrays a region is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TileArray {
    Colour,
    Distance,
}

/// One region of a slot's record, its bytes as stored.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TileRegion<'a> {
    pub(crate) array: TileArray,
    pub(crate) mip: u32,
    pub(crate) origin: wgpu::Origin3d,
    pub(crate) extent: wgpu::Extent3d,
    pub(crate) data: &'a [u8],
    pub(crate) bytes_per_row: u32,
    /// Texel rows, or block rows of a compressed format.
    pub(crate) rows: u32,
}

impl SlotLayout {
    /// Bytes of one tile's colour chain and of its distance tile.
    pub(crate) fn tile_bytes(self) -> (usize, usize) {
        (
            reflection_probe_colour_chain_bytes(
                self.atlas_format,
                self.tile_dimension,
                self.colour_mip_count,
            )
            .unwrap_or(0),
            (self.tile_dimension * self.tile_dimension * 2) as usize,
        )
    }

    /// A whole tile record's regions in `slot`: every colour mip at its own
    /// place, then the distance tile, as stored.
    pub(crate) fn regions<'a>(
        self,
        slot: u32,
        chain: &'a [u8],
        distance: &'a [u8],
    ) -> Vec<TileRegion<'a>> {
        let mut regions = Vec::with_capacity(self.colour_mip_count as usize + 1);
        let mut start = 0;
        for mip in 0..self.colour_mip_count {
            let edge = reflection_probe_colour_mip_dimension(self.tile_dimension, mip);
            let rows = if self.atlas_format == IRRADIANCE_FORMAT_BC6H {
                edge / 4
            } else {
                edge
            };
            let len = reflection_probe_tile_bytes(self.atlas_format, edge)
                .expect("a pool is built over a known colour format");
            let data = &chain[start..start + len];
            start += len;
            regions.push(TileRegion {
                array: TileArray::Colour,
                mip,
                origin: self.origin(slot, edge),
                extent: tile_extent(edge),
                data,
                bytes_per_row: data.len() as u32 / rows,
                rows,
            });
        }
        regions.push(TileRegion {
            array: TileArray::Distance,
            mip: 0,
            origin: self.origin(slot, self.tile_dimension),
            extent: tile_extent(self.tile_dimension),
            data: distance,
            bytes_per_row: self.tile_dimension * 2,
            rows: self.tile_dimension,
        });
        regions
    }

    /// Water's slot is its layer; a world slot is a quarter of layer
    /// `slot / 4` at every mip.
    fn origin(self, slot: u32, edge: u32) -> wgpu::Origin3d {
        let ([x, y], z) = match self.class {
            ReflectionProbeClass::Water => ([0, 0], slot),
            ReflectionProbeClass::World => (world_slot_origin(slot, edge), world_slot_layer(slot)),
        };
        wgpu::Origin3d { x, y, z }
    }
}

fn tile_extent(edge: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: edge,
        height: edge,
        depth_or_array_layers: 1,
    }
}

/// Byte offset of `slot`'s row in its table.
pub(crate) fn row_offset(slot: u32) -> u64 {
    (FLUID_PROBE_TABLE_HEADER_BYTES + slot as usize * FLUID_PROBE_STRIDE) as u64
}
