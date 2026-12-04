// The level-format sections stage keys read by digest, each over its own wire bytes.
// See: context/lib/build_pipeline.md §Build Cache (Key inputs)

use postretro_level_format::animated_light_chunks::AnimatedLightChunksSection;
use postretro_level_format::animated_light_weight_maps::AnimatedLightWeightMapsSection;
use postretro_level_format::cell_locator::CellLocatorSection;
use postretro_level_format::delta_sh_volumes::DeltaShVolumesSection;
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::lightmap::LightmapSection;
use postretro_level_format::portals::PortalsSection;
use postretro_level_format::probe_depth_tiles::ProbeDepthTilesSection;
use postretro_level_format::sh_volume::OctahedralShVolumeSection;
use postretro_level_format::teleporters::TeleportersSection;

use super::{DigestSubject, DigestWriter, Digestible};

/// Sections whose `write_to` streams exactly the bytes `to_bytes` returns.
macro_rules! digest_by_write_to {
    ($($section:ty => $subject:ident),* $(,)?) => {$(
        impl Digestible for $section {
            const SUBJECT: DigestSubject = DigestSubject::$subject;

            fn write_canonical(&self, out: &mut DigestWriter) -> anyhow::Result<()> {
                Ok(self.write_to(out)?)
            }
        }
    )*};
}

digest_by_write_to! {
    LightmapSection => Lightmap,
    AnimatedLightWeightMapsSection => AnimatedLightWeightMaps,
    AnimatedLightChunksSection => AnimatedLightChunks,
    DeltaShVolumesSection => DeltaShVolumes,
    EnvironmentVolumesSection => EnvironmentVolumes,
    ProbeDepthTilesSection => ProbeDepthTiles,
    PortalsSection => Portals,
    CellLocatorSection => CellLocator,
    TeleportersSection => Teleporters,
}

/// Id 34 refuses a section that breaks its wire contract, as `try_to_bytes`
/// does, before writing anything.
impl Digestible for OctahedralShVolumeSection {
    const SUBJECT: DigestSubject = DigestSubject::OctahedralShVolume;

    fn write_canonical(&self, out: &mut DigestWriter) -> anyhow::Result<()> {
        self.try_write_to(out)
            .map_err(|e| anyhow::anyhow!("packed SH volume violates its wire contract: {e}"))
    }
}
