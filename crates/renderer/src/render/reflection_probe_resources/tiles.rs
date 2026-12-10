// Where an install's record and tiles come from: a whole section (an all-resident load, or tests), or the tiles a streamed drain read. Either way they upload as stored.
// See: context/lib/resource_management.md §5.3 · context/lib/rendering_pipeline.md §7.3a

use postretro_level_format::reflection_probes::{
    ReflectionProbeClass, ReflectionProbeRecord, ReflectionProbesSection,
};

/// An installed probe's record and its whole stored tiles in one class: its
/// colour chain (every mip in sequence, each with its own border) and its
/// distance tile. Only probes the batch installs are asked for.
pub(crate) trait ProbeRecordTiles {
    fn record(&self, probe: u32) -> &ReflectionProbeRecord;
    fn colour_chain(&self, class: ReflectionProbeClass, probe: u32) -> &[u8];
    fn distance(&self, class: ReflectionProbeClass, probe: u32) -> &[u8];
}

impl ProbeRecordTiles for ReflectionProbesSection {
    fn record(&self, probe: u32) -> &ReflectionProbeRecord {
        &self.probes[probe as usize]
    }

    fn colour_chain(&self, class: ReflectionProbeClass, probe: u32) -> &[u8] {
        let tiles = self.class_tiles(class);
        let chain = tiles
            .colour_chain_bytes(self.atlas_format)
            .expect("a section whose class installs has a valid chain");
        let tile = tile_of(self, class, probe);
        &tiles.colour[tile * chain..(tile + 1) * chain]
    }

    fn distance(&self, class: ReflectionProbeClass, probe: u32) -> &[u8] {
        self.distance_tile(class, tile_of(self, class, probe))
    }
}

fn tile_of(section: &ReflectionProbesSection, class: ReflectionProbeClass, probe: u32) -> usize {
    section.probes[probe as usize]
        .tile(class)
        .expect("only a probe holding a tile in the pool's class installs there") as usize
}
