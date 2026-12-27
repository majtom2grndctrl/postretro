//! The SH volumes: whole, on a level that does not stream them, and otherwise
//! the tables and textures its streamed pool leaves out.

use super::{LevelLoad, product, storage_bytes, volumes};
use crate::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use crate::delta_sh_volumes::DeltaShVolumesSection;
use crate::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use crate::direct_sh_volume::DirectShVolumeSection;
use crate::lightmap::IRRADIANCE_FORMAT_BC6H;
use crate::probe_depth_tiles::probe_depth_tile_texture_bytes;
use crate::sh_volume::OctahedralShVolumeSection;

const RGBA16F_TEXEL_BYTES: u64 = 8;
const BC6H_BLOCK_BYTES: u64 = 16;
/// The depth moments' RGBA16UI texel, one for each lattice probe.
const MOMENT_TEXEL_BYTES: u64 = 8;
/// The one BC6H block bound for an absent direct base.
const DIRECT_BASE_DUMMY_BYTES: u64 = BC6H_BLOCK_BYTES;
/// Lattice probes along an affinity cell's side.
const AFFINITY_FACTOR: u32 = 4;
/// Each affinity cell's row range and its share of the compaction table: a
/// probe mask and a coarsening level.
const CELL_BYTES: u64 = 8 + 12;
/// A probe's word in a compose pass's indirection table.
const INDIRECTION_BYTES: u64 = 4;

/// How a level holds its SH volumes. The runtime streams a level that has ids
/// 49 and 50.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShLoad {
    /// The atlases and sparse tiles are a window pool, priced by
    /// [`crate::pool_window_cost`].
    Streamed(StreamedShLoad),
    Whole(WholeShLoad),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamedShLoad {
    pub grid_dimensions: [u32; 3],
    /// Id 35 or id 41 is present.
    pub direct: bool,
    /// Id 45 is present.
    pub animated_direct: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WholeShLoad {
    pub grid_dimensions: [u32; 3],
    pub base: ShAtlasLoad,
    pub direct: Option<ShAtlasLoad>,
    pub indirect_delta: ShDeltaLoad,
    pub direct_delta: ShDeltaLoad,
    /// `None` runs no animated-direct pass, where the other two families' empty
    /// tables still bind.
    pub animated_direct_delta: Option<ShDeltaLoad>,
}

impl WholeShLoad {
    pub fn of_sections(
        base: &OctahedralShVolumeSection,
        direct: Option<&DirectShVolumeSection>,
        indirect_delta: Option<&DeltaShVolumesSection>,
        direct_delta: Option<&DirectShDeltaVolumesSection>,
        animated_direct_delta: Option<&AnimatedDirectShDeltaVolumesSection>,
    ) -> Self {
        let delta = |lights: &[u32], tiles: &[u16]| ShDeltaLoad {
            entries: lights.len() as u64,
            tile_f16: tiles.len() as u64,
        };
        Self {
            grid_dimensions: base.grid_dimensions,
            base: ShAtlasLoad {
                format: base.irradiance_format,
                dimensions: base.atlas_dimensions,
                layers: base.layer_count,
            },
            direct: direct.map(|direct| ShAtlasLoad {
                format: direct.irradiance_format,
                dimensions: direct.atlas_dimensions,
                layers: direct.layer_count,
            }),
            indirect_delta: indirect_delta.map_or_else(ShDeltaLoad::default, |section| {
                delta(&section.affinity_lights, &section.delta_subblocks)
            }),
            direct_delta: direct_delta.map_or_else(ShDeltaLoad::default, |section| {
                delta(&section.affinity_lights, &section.delta_subblocks)
            }),
            animated_direct_delta: animated_direct_delta
                .map(|section| delta(&section.affinity_lights, &section.delta_subblocks)),
        }
    }
}

/// A stored atlas's array.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShAtlasLoad {
    /// `lightmap::IRRADIANCE_FORMAT_BC6H` or `IRRADIANCE_FORMAT_RGBA16F`.
    pub format: u32,
    pub dimensions: [u32; 2],
    pub layers: u32,
}

impl ShAtlasLoad {
    /// An atlas with no texel binds one texel, or one block.
    fn stored_bytes(&self) -> u64 {
        let texels = self.dimensions.map(|side| side.max(1));
        let layers = u64::from(self.layers.max(1));
        if self.format == IRRADIANCE_FORMAT_BC6H {
            let [width, height] = texels.map(|side| u64::from(side.div_ceil(4)));
            width
                .saturating_mul(height)
                .saturating_mul(layers)
                .saturating_mul(BC6H_BLOCK_BYTES)
        } else {
            self.composed_bytes()
        }
    }

    /// An RGBA16F array of the same shape, which a compose pass writes.
    fn composed_bytes(&self) -> u64 {
        product([
            self.dimensions[0].max(1),
            self.dimensions[1].max(1),
            self.layers.max(1),
        ])
        .saturating_mul(RGBA16F_TEXEL_BYTES)
    }
}

/// One sparse family held whole.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShDeltaLoad {
    pub entries: u64,
    pub tile_f16: u64,
}

impl ShDeltaLoad {
    /// The tiles, each entry's light and tile offset, and the per-cell tables,
    /// which an absent family binds zeroed.
    fn bytes(&self, cells: u64) -> u64 {
        let entries = self.entries.saturating_mul(4);
        total([
            storage_bytes(self.tile_f16.saturating_mul(2), 4),
            storage_bytes(entries, 4),
            entries,
            cells.saturating_mul(CELL_BYTES),
        ])
    }
}

pub(super) fn bytes(level: &LevelLoad<'_>) -> u64 {
    let Some(sh) = &level.sh else {
        return 0;
    };
    let depth_tiles = level.probe_depth_tiles.map_or(0, |section| {
        probe_depth_tile_texture_bytes(u32::try_from(section.tile_count()).unwrap_or(u32::MAX))
    });
    let grid = match sh {
        ShLoad::Streamed(load) => load.grid_dimensions,
        ShLoad::Whole(load) => load.grid_dimensions,
    };
    let moments = product(grid.map(|side| side.max(1))).saturating_mul(MOMENT_TEXEL_BYTES);
    let volumes_and_tables = match sh {
        ShLoad::Streamed(load) => streamed_tables(load),
        ShLoad::Whole(load) => whole_volumes(load),
    };
    total([
        moments,
        depth_tiles,
        volumes_and_tables,
        volumes::scatter_bytes(level),
    ])
}

/// A damaged file's sizes must not wrap to a small figure.
fn total<const N: usize>(bytes: [u64; N]) -> u64 {
    bytes.into_iter().fold(0, u64::saturating_add)
}

fn affinity_cells(grid: [u32; 3]) -> u64 {
    product(grid.map(|side| side.div_ceil(AFFINITY_FACTOR).max(1)))
}

fn indirection_bytes(grid: [u32; 3]) -> u64 {
    storage_bytes(product(grid).saturating_mul(INDIRECTION_BYTES), 4)
}

/// One indirection table every pass shares, and each carrier's per-cell tables.
/// A direct compose always carries the promotion family, present or not.
fn streamed_tables(load: &StreamedShLoad) -> u64 {
    let families =
        1 + u64::from(load.direct || load.animated_direct) + u64::from(load.animated_direct);
    let tables = affinity_cells(load.grid_dimensions).saturating_mul(families * CELL_BYTES);
    indirection_bytes(load.grid_dimensions).saturating_add(tables)
}

/// Every atlas and every family's storage. Here each compose pass binds an
/// indirection table of its own.
fn whole_volumes(load: &WholeShLoad) -> u64 {
    let cells = affinity_cells(load.grid_dimensions);
    let indirection = indirection_bytes(load.grid_dimensions);
    let mut bytes = total([
        load.base.stored_bytes(),
        load.base.composed_bytes(),
        load.indirect_delta.bytes(cells),
        indirection,
        load.direct
            .map_or(DIRECT_BASE_DUMMY_BYTES, |direct| direct.stored_bytes()),
    ]);
    if load.direct.is_some() || load.animated_direct_delta.is_some() {
        // The promotion-free atlas and the promotion handoff atlas.
        let composed = load.direct.unwrap_or(load.base).composed_bytes();
        let promoted = load.direct_delta.bytes(cells);
        bytes = total([bytes, composed, composed, promoted, indirection]);
        if let Some(animated) = load.animated_direct_delta {
            bytes = total([bytes, composed, animated.bytes(cells), indirection]);
        }
    }
    bytes
}
