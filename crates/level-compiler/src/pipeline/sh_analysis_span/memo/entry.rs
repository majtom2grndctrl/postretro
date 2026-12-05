// The SH analysis memo's entry: the span's output sections as their wire bytes, and the warnings it emitted.
// See: context/lib/build_pipeline.md §Build Cache (SH analysis)

use std::io::{self, Write};

use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::delta_sh_volumes::DeltaShVolumesSection;
use postretro_level_format::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use postretro_level_format::direct_sh_volume::DirectShVolumeSection;
use postretro_level_format::entity_shadow_lights::EntityShadowLightsSection;
use postretro_level_format::sh_volume::OctahedralShVolumeSection;

/// The span's output sections, as a cold build emits them: ids 27, 40, 41
/// and 45 after the drop, coarsening, compaction and cap, and ids 34 and 35
/// both packed and encoded. The mover channel is never stored: its direct
/// finish runs over these on a hit as on a miss.
pub(crate) struct AnalysisOutputs {
    pub(crate) indirect_deltas: Option<DeltaShVolumesSection>,
    pub(crate) entity_shadow_lights: Option<EntityShadowLightsSection>,
    pub(crate) direct_deltas: Option<DirectShDeltaVolumesSection>,
    pub(crate) animated_direct_deltas: Option<AnimatedDirectShDeltaVolumesSection>,
    pub(crate) packed_sh_volume: OctahedralShVolumeSection,
    pub(crate) sh_volume: OctahedralShVolumeSection,
    pub(crate) packed_direct: Option<DirectShVolumeSection>,
    pub(crate) direct_volume: Option<DirectShVolumeSection>,
    /// The warnings the span emitted that no served section replays: a
    /// hit emits them again, so a warm build warns as a cold one.
    pub(crate) warnings: Vec<String>,
}

/// [`AnalysisOutputs`] by reference, for the write.
pub(crate) struct AnalysisOutputRefs<'a> {
    pub(crate) indirect_deltas: Option<&'a DeltaShVolumesSection>,
    pub(crate) entity_shadow_lights: Option<&'a EntityShadowLightsSection>,
    pub(crate) direct_deltas: Option<&'a DirectShDeltaVolumesSection>,
    pub(crate) animated_direct_deltas: Option<&'a AnimatedDirectShDeltaVolumesSection>,
    pub(crate) packed_sh_volume: &'a OctahedralShVolumeSection,
    pub(crate) sh_volume: &'a OctahedralShVolumeSection,
    pub(crate) packed_direct: Option<&'a DirectShVolumeSection>,
    pub(crate) direct_volume: Option<&'a DirectShVolumeSection>,
    pub(crate) warnings: &'a [String],
}

/// One slot's length, or `None` for an absent section.
type SlotLen = Option<usize>;

/// The entry's payload length and its slots' lengths, in write order, or
/// `Err` when a section refuses its wire contract.
pub(crate) fn entry_len(outputs: &AnalysisOutputRefs<'_>) -> anyhow::Result<u64> {
    let slots: [SlotLen; 8] = [
        outputs.indirect_deltas.map(DeltaShVolumesSection::byte_len),
        outputs
            .entity_shadow_lights
            .map(EntityShadowLightsSection::byte_len),
        outputs
            .direct_deltas
            .map(DirectShDeltaVolumesSection::byte_len),
        outputs
            .animated_direct_deltas
            .map(AnimatedDirectShDeltaVolumesSection::try_byte_len)
            .transpose()?,
        Some(outputs.packed_sh_volume.try_byte_len()?),
        Some(outputs.sh_volume.try_byte_len()?),
        outputs
            .packed_direct
            .map(DirectShVolumeSection::try_byte_len)
            .transpose()?,
        outputs
            .direct_volume
            .map(DirectShVolumeSection::try_byte_len)
            .transpose()?,
    ];
    let sections: usize = slots
        .iter()
        .map(|slot| 1 + slot.map_or(0, |len| 8 + len))
        .sum();
    let warnings: usize = outputs
        .warnings
        .iter()
        .map(|warning| 4 + warning.len())
        .sum();
    Ok((sections + 4 + warnings) as u64)
}

/// The entry: per slot a present byte, then the section's `u64` length and
/// wire bytes; then a `u32` warning count and each warning's `u32` length
/// and UTF-8 bytes. Slots in order: ids 27, 40, 41, 45, packed 34,
/// encoded 34, packed 35, encoded 35.
pub(crate) fn write_entry(
    writer: &mut dyn Write,
    outputs: &AnalysisOutputRefs<'_>,
) -> io::Result<()> {
    write_slot(
        writer,
        outputs.indirect_deltas,
        DeltaShVolumesSection::byte_len,
        |section, out| section.write_to(out),
    )?;
    write_slot(
        writer,
        outputs.entity_shadow_lights,
        EntityShadowLightsSection::byte_len,
        |section, out| section.write_to(out),
    )?;
    write_slot(
        writer,
        outputs.direct_deltas,
        DirectShDeltaVolumesSection::byte_len,
        |section, out| section.write_to(out),
    )?;
    write_slot(
        writer,
        outputs.animated_direct_deltas,
        |section| section.try_byte_len().unwrap_or(0),
        |section, out| section.try_write_to(out).map_err(io::Error::other),
    )?;
    for volume in [outputs.packed_sh_volume, outputs.sh_volume] {
        write_slot(
            writer,
            Some(volume),
            |section| section.try_byte_len().unwrap_or(0),
            |section, out| section.try_write_to(out).map_err(io::Error::other),
        )?;
    }
    for direct in [outputs.packed_direct, outputs.direct_volume] {
        write_slot(
            writer,
            direct,
            |section| section.try_byte_len().unwrap_or(0),
            |section, out| section.try_write_to(out).map_err(io::Error::other),
        )?;
    }
    writer.write_all(&(outputs.warnings.len() as u32).to_le_bytes())?;
    for warning in outputs.warnings {
        writer.write_all(&(warning.len() as u32).to_le_bytes())?;
        writer.write_all(warning.as_bytes())?;
    }
    Ok(())
}

fn write_slot<T>(
    writer: &mut dyn Write,
    section: Option<&T>,
    len: impl Fn(&T) -> usize,
    write: impl Fn(&T, &mut dyn Write) -> io::Result<()>,
) -> io::Result<()> {
    match section {
        Some(section) => {
            writer.write_all(&[1])?;
            writer.write_all(&(len(section) as u64).to_le_bytes())?;
            write(section, writer)
        }
        None => writer.write_all(&[0]),
    }
}

/// Decode an entry, or `None` when it is malformed: a slot that does not
/// decode, a packed id 35 without its encoded form or the reverse, or
/// trailing bytes.
pub(crate) fn decode_entry(bytes: &[u8]) -> Option<AnalysisOutputs> {
    let mut reader = Reader { bytes, at: 0 };
    let indirect_deltas = reader.slot(|b| DeltaShVolumesSection::from_bytes(b).ok())?;
    let entity_shadow_lights = reader.slot(|b| EntityShadowLightsSection::from_bytes(b).ok())?;
    let direct_deltas = reader.slot(|b| DirectShDeltaVolumesSection::from_bytes(b).ok())?;
    let animated_direct_deltas =
        reader.slot(|b| AnimatedDirectShDeltaVolumesSection::from_bytes(b).ok())?;
    let packed_sh_volume = reader.slot(|b| OctahedralShVolumeSection::from_bytes(b).ok())??;
    let sh_volume = reader.slot(|b| OctahedralShVolumeSection::from_bytes(b).ok())??;
    let packed_direct = reader.slot(|b| DirectShVolumeSection::from_bytes(b).ok())?;
    let direct_volume = reader.slot(|b| DirectShVolumeSection::from_bytes(b).ok())?;
    if packed_direct.is_some() != direct_volume.is_some() {
        return None;
    }
    let count = reader.u32()?;
    let mut warnings = Vec::new();
    for _ in 0..count {
        let len = reader.u32()? as usize;
        warnings.push(String::from_utf8(reader.take(len)?.to_vec()).ok()?);
    }
    (reader.at == bytes.len()).then_some(AnalysisOutputs {
        indirect_deltas,
        entity_shadow_lights,
        direct_deltas,
        animated_direct_deltas,
        packed_sh_volume,
        sh_volume,
        packed_direct,
        direct_volume,
        warnings,
    })
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(len)?;
        let taken = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(taken)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    /// One slot: `Some(None)` absent, `Some(Some(section))` present and
    /// decoded, `None` malformed.
    fn slot<T>(&mut self, decode: impl FnOnce(&[u8]) -> Option<T>) -> Option<Option<T>> {
        match self.take(1)?[0] {
            0 => Some(None),
            1 => {
                let len = usize::try_from(self.u64()?).ok()?;
                decode(self.take(len)?).map(Some)
            }
            _ => None,
        }
    }
}
