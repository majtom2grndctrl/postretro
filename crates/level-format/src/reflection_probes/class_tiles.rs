// Section 54's per-class tiles: the water class (the authored tile at mip 0) and the world-face class (the halved edge and its chain), each a colour and a distance region of fixed-size tiles in tile-index order.
// See: context/lib/resource_management.md §5.3 · build_pipeline.md §PRL section IDs (id 54)

use super::{
    REFLECTION_PROBE_NO_TILE, ReflectionProbeRecord, ReflectionProbesSection,
    reflection_probe_colour_chain_bytes, reflection_probe_colour_mip_dimension,
    reflection_probe_distance_tile_bytes, reflection_probe_tile_bytes,
};

/// Which pool a tile belongs to. A probe binding fluid faces has a water
/// tile, one binding world faces a world tile, and one binding both a tile in
/// each, so each reader binds one class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReflectionProbeClass {
    Water,
    World,
}

impl ReflectionProbeClass {
    pub const ALL: [Self; 2] = [Self::Water, Self::World];
}

impl std::fmt::Display for ReflectionProbeClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Water => "water",
            Self::World => "world",
        })
    }
}

/// One class's tiles. Every tile is fixed-size, so a tile is read by offset
/// arithmetic: tile `i`'s colour chain starts at `i` chains, its distance
/// tile at `i` distance tiles.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReflectionProbeClassTiles {
    /// Edge in texels, border included, of the class's colour mip 0 and its
    /// distance tile; 0 with a mip count of 0 when the class holds no tile.
    pub tile_dimension: u32,
    pub colour_mip_count: u32,
    /// Per tile in index order, its colour chain: mips 0..count in sequence,
    /// each a halving of the last with its own 1-texel wrapped border.
    pub colour: Vec<u8>,
    /// Per tile in index order, one little-endian f16 distance tile at
    /// `tile_dimension`, 0 meaning no surface.
    pub distances: Vec<u8>,
}

impl ReflectionProbeClassTiles {
    /// No tile: the header's 0 edge and 0 mips.
    pub const EMPTY: Self = Self {
        tile_dimension: 0,
        colour_mip_count: 0,
        colour: Vec::new(),
        distances: Vec::new(),
    };

    /// Bytes of one tile's colour chain in `atlas_format`, or `None` for an
    /// unknown format or an invalid chain.
    pub fn colour_chain_bytes(&self, atlas_format: u32) -> Option<usize> {
        reflection_probe_colour_chain_bytes(
            atlas_format,
            self.tile_dimension,
            self.colour_mip_count,
        )
    }

    /// Bytes of one distance tile in `distance_format`.
    pub fn distance_tile_bytes(&self, distance_format: u32) -> Option<usize> {
        reflection_probe_distance_tile_bytes(distance_format, self.tile_dimension)
    }
}

impl ReflectionProbeRecord {
    /// This probe's tile index in `class`, or `None` when it holds none.
    pub fn tile(&self, class: ReflectionProbeClass) -> Option<u32> {
        let tile = match class {
            ReflectionProbeClass::Water => self.water_tile,
            ReflectionProbeClass::World => self.world_tile,
        };
        (tile != REFLECTION_PROBE_NO_TILE).then_some(tile)
    }
}

impl ReflectionProbesSection {
    /// `class`'s tiles.
    pub fn class_tiles(&self, class: ReflectionProbeClass) -> &ReflectionProbeClassTiles {
        match class {
            ReflectionProbeClass::Water => &self.water,
            ReflectionProbeClass::World => &self.world,
        }
    }

    /// How many probes hold a tile in `class`, its region's tile count.
    pub fn tile_count(&self, class: ReflectionProbeClass) -> usize {
        self.probes
            .iter()
            .filter(|probe| probe.tile(class).is_some())
            .count()
    }

    /// Colour mip `mip` of `class`'s tile `tile`.
    pub fn colour_tile(&self, class: ReflectionProbeClass, tile: usize, mip: u32) -> &[u8] {
        let tiles = self.class_tiles(class);
        assert!(
            mip < tiles.colour_mip_count,
            "mip {mip} is past the {} {class} colour mips",
            tiles.colour_mip_count
        );
        let chain = tiles
            .colour_chain_bytes(self.atlas_format)
            .expect("a decoded or compiled section has a known atlas format and a valid chain");
        let mip_bytes = |m: u32| {
            reflection_probe_tile_bytes(
                self.atlas_format,
                reflection_probe_colour_mip_dimension(tiles.tile_dimension, m),
            )
            .expect("a decoded or compiled section has a known atlas format")
        };
        let start = tile * chain + (0..mip).map(mip_bytes).sum::<usize>();
        &tiles.colour[start..start + mip_bytes(mip)]
    }

    /// `class`'s distance tile `tile` (little-endian f16).
    pub fn distance_tile(&self, class: ReflectionProbeClass, tile: usize) -> &[u8] {
        let tiles = self.class_tiles(class);
        let bytes = tiles
            .distance_tile_bytes(self.distance_format)
            .expect("a decoded or compiled section has a known distance format");
        &tiles.distances[tile * bytes..(tile + 1) * bytes]
    }
}
