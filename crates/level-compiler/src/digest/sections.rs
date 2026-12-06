// The level-format sections stage keys read by digest, each over its own wire bytes.
// See: context/lib/build_pipeline.md §Build Cache (Key inputs)

use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::animated_light_chunks::AnimatedLightChunksSection;
use postretro_level_format::animated_light_weight_maps::AnimatedLightWeightMapsSection;
use postretro_level_format::cell_locator::CellLocatorSection;
use postretro_level_format::delta_sh_volumes::DeltaShVolumesSection;
use postretro_level_format::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use postretro_level_format::direct_sh_volume::DirectShVolumeSection;
use postretro_level_format::entity_shadow_lights::EntityShadowLightsSection;
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::lightmap::LightmapSection;
use postretro_level_format::mover_probe_channel::{
    MoverChannelBlock, MoverPayloadPlacement, MoverProbeChannelSection,
};
use postretro_level_format::portals::PortalsSection;
use postretro_level_format::probe_depth_tiles::ProbeDepthTilesSection;
use postretro_level_format::sh_volume::OctahedralShVolumeSection;
use postretro_level_format::teleporters::TeleportersSection;

use std::io::Write;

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
    EntityShadowLightsSection => PreAnalysisEntityShadowLights,
    DirectShDeltaVolumesSection => PreAnalysisDirectShDeltaVolumes,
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

/// Id 35 refuses a section that breaks its wire contract, as `try_to_bytes`
/// does, before writing anything.
impl Digestible for DirectShVolumeSection {
    const SUBJECT: DigestSubject = DigestSubject::PreAnalysisDirectShVolume;

    fn write_canonical(&self, out: &mut DigestWriter) -> anyhow::Result<()> {
        self.try_write_to(out)
            .map_err(|e| anyhow::anyhow!("direct SH volume violates its wire contract: {e}"))
    }
}

/// Id 45 refuses a section that breaks its wire contract, as `try_to_bytes`
/// does, before writing anything.
impl Digestible for AnimatedDirectShDeltaVolumesSection {
    const SUBJECT: DigestSubject = DigestSubject::PreAnalysisAnimatedDirectShDeltaVolumes;

    fn write_canonical(&self, out: &mut DigestWriter) -> anyhow::Result<()> {
        self.try_write_to(out).map_err(|e| {
            anyhow::anyhow!("animated direct SH deltas violate their wire contract: {e}")
        })
    }
}

/// Id 57's wire bytes, then each streamed block's held payload, which the
/// wire bytes leave for id 50: a block's placement does not hide what it
/// holds from a key.
impl Digestible for MoverProbeChannelSection {
    const SUBJECT: DigestSubject = DigestSubject::ProvisionalMoverProbeChannel;

    fn write_canonical(&self, out: &mut DigestWriter) -> anyhow::Result<()> {
        self.write_to(out)?;
        let streams = |block| self.placement(block) != MoverPayloadPlacement::Resident;
        if streams(MoverChannelBlock::Direct) {
            write_held(out, &self.visibility)?;
            write_held_halves(out, &self.own_tiles)?;
        }
        if streams(MoverChannelBlock::Bounce) {
            write_held_halves(out, &self.bounce_tiles)?;
        }
        Ok(())
    }
}

/// A held payload, length first, so two payloads never run together.
fn write_held(out: &mut DigestWriter, bytes: &[u8]) -> std::io::Result<()> {
    out.write_all(&(bytes.len() as u64).to_le_bytes())?;
    out.write_all(bytes)
}

fn write_held_halves(out: &mut DigestWriter, halves: &[u16]) -> std::io::Result<()> {
    out.write_all(&(halves.len() as u64).to_le_bytes())?;
    for chunk in halves.chunks(4096) {
        let bytes: Vec<u8> = chunk.iter().flat_map(|half| half.to_le_bytes()).collect();
        out.write_all(&bytes)?;
    }
    Ok(())
}
