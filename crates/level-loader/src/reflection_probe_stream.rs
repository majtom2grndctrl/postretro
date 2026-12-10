//! Reflection-probe residency at load: the one rule choosing stream or
//! all-resident, the records-only decode a streamed level takes, and the
//! retained-file tile source its reads go through.
//! See: context/lib/resource_management.md §5.3 · context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use std::ops::Range;
use std::sync::Arc;

use postretro_level_format::SectionId;
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_HEADER_BYTES, ReflectionProbeClass, ReflectionProbeTileLayout,
    ReflectionProbesSection, WATER_PROBE_CEILING, WORLD_PROBE_CEILING,
    reflection_probe_distance_tile_valid,
};

use crate::ReflectionProbeStreamingMode;
use crate::prl::PrlLoadError;
use crate::prl_container::PrlContainer;
use crate::prl_file::{PrlFile, PrlReadCounters};
use crate::sh_stream::read_vec_at;

/// How a level's probes reside, chosen once at load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReflectionProbeResidency {
    /// Every probe of each class installs at level install.
    AllResident,
    /// Pools at their streamed size, filled by demand.
    Stream {
        /// `all-resident` was asked for but a class passes its ceiling:
        /// per class (water, world) its probe count, else 0. The session
        /// warns once naming each count, and streams both pools.
        past_ceiling: [usize; 2],
    },
}

/// The one residency rule. A level without a usable id 51 (`residency_usable`
/// false, or a section carrying an empty relation and zero bounds) loads
/// all-resident in either mode: its compile kept the level-wide cap, so every
/// class fits its ceiling. Otherwise `stream` streams, and `all-resident`
/// loads all-resident unless a class passes its ceiling, when both pools
/// stream. Reads records alone, so it decides before any tile is read.
pub fn select_reflection_probe_residency(
    requested: ReflectionProbeStreamingMode,
    section: &ReflectionProbesSection,
    residency_usable: bool,
) -> ReflectionProbeResidency {
    let compiled_without_id51 = section.relation.is_empty()
        && section.water_pool_bound == 0
        && section.world_pool_bound == 0;
    if compiled_without_id51 || !residency_usable {
        return ReflectionProbeResidency::AllResident;
    }
    match requested {
        ReflectionProbeStreamingMode::Stream => ReflectionProbeResidency::Stream {
            past_ceiling: [0, 0],
        },
        ReflectionProbeStreamingMode::AllResident => {
            let past = |class, ceiling| {
                let count = section.tile_count(class);
                if count > ceiling { count } else { 0 }
            };
            let past_ceiling = [
                past(ReflectionProbeClass::Water, WATER_PROBE_CEILING),
                past(ReflectionProbeClass::World, WORLD_PROBE_CEILING),
            ];
            if past_ceiling == [0, 0] {
                ReflectionProbeResidency::AllResident
            } else {
                ReflectionProbeResidency::Stream { past_ceiling }
            }
        }
    }
}

/// A streamed level's tile source: the retained PRL file and where each
/// class's fixed-size tiles sit in section 54. Reads only tile bytes, and
/// only whole tiles as stored; the level keeps no tile in memory.
pub struct ReflectionProbeStreamSource {
    file: Arc<PrlFile>,
    /// The section's absolute file offset.
    section_offset: u64,
    layout: ReflectionProbeTileLayout,
    past_ceiling: [usize; 2],
    content_tag: [u8; 32],
}

/// The file handle is left out, so two loads of one level read alike.
impl std::fmt::Debug for ReflectionProbeStreamSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReflectionProbeStreamSource")
            .field("section_offset", &self.section_offset)
            .field("layout", &self.layout)
            .field("past_ceiling", &self.past_ceiling)
            .field("content_tag", &self.content_tag)
            .finish_non_exhaustive()
    }
}

impl ReflectionProbeStreamSource {
    /// Tile `tile` of `class`: its whole colour chain and its distance tile,
    /// as absolute file ranges; `None` past the class's region.
    pub fn tile_ranges(
        &self,
        class: ReflectionProbeClass,
        tile: u32,
    ) -> Option<(Range<u64>, Range<u64>)> {
        let (colour, distance) = self.layout.region(class).tile_ranges(tile)?;
        let at =
            |range: Range<u64>| self.section_offset + range.start..self.section_offset + range.end;
        Some((at(colour), at(distance)))
    }

    /// Bytes one `class` install moves: a colour chain and a distance tile.
    pub fn tile_bytes(&self, class: ReflectionProbeClass) -> u64 {
        self.layout.region(class).tile_bytes()
    }

    /// One counted positional read of an absolute span inside the tile
    /// regions; a span reaching outside them is refused before allocation.
    pub fn read_file_span(&self, span: Range<u64>) -> Result<Vec<u8>, PrlLoadError> {
        let start = self.section_offset + self.layout.tiles_start();
        let end = self.section_offset + self.layout.tiles_end();
        if span.start > span.end || span.start < start || span.end > end {
            return Err(stream_error(format!(
                "file span {}..{} is outside the id-54 tile regions {start}..{end}",
                span.start, span.end
            )));
        }
        read_vec_at(
            &self.file,
            span.start,
            span.end - span.start,
            "id-54 tile span",
        )
    }

    /// Whether a read distance tile holds only stored distances, as the
    /// whole-section decoder checks of every distance region.
    pub fn distance_tile_valid(bytes: &[u8]) -> bool {
        reflection_probe_distance_tile_valid(bytes)
    }

    /// Per class (water, world), its probe count when an `all-resident`
    /// request passed its ceiling and the level streams instead, else 0.
    pub fn past_ceiling(&self, class: ReflectionProbeClass) -> usize {
        match class {
            ReflectionProbeClass::Water => self.past_ceiling[0],
            ReflectionProbeClass::World => self.past_ceiling[1],
        }
    }

    /// The level's identity for its reads: the container table and the
    /// section's records prefix.
    pub fn content_tag(&self) -> [u8; 32] {
        self.content_tag
    }

    /// The level file's per-section read counters.
    pub fn read_counters(&self) -> &Arc<PrlReadCounters> {
        self.file.read_counters()
    }
}

/// What section 54 decoded to: the section (records only when it streams),
/// its resolved residency, and the tile source a streamed level reads.
pub(crate) struct DecodedReflectionProbes {
    pub(crate) section: Option<ReflectionProbesSection>,
    pub(crate) mode: ReflectionProbeStreamingMode,
    pub(crate) stream: Option<Arc<ReflectionProbeStreamSource>>,
}

/// Decode section 54 for its residency. With a retained file and a usable
/// id 51, the records prefix is read alone; a level that then streams reads
/// no tile byte at load. Anything else reads and decodes the whole section
/// as before. `check` validates a decoded section's bindings against the
/// level's other sections.
pub(crate) fn decode_reflection_probes_for_residency(
    container: &PrlContainer,
    requested: ReflectionProbeStreamingMode,
    residency_usable: bool,
    check: impl Fn(&ReflectionProbesSection) -> Result<(), PrlLoadError>,
) -> Result<DecodedReflectionProbes, PrlLoadError> {
    let id = SectionId::ReflectionProbes as u32;
    if let (Some(file), true) = (container.retained_file(), residency_usable)
        && let Some(section_len) = container.validated_section_len(id)?
        && let Some(decoded) = decode_records_prefix(container, section_len)?
    {
        let (records, layout, prefix) = decoded;
        check(&records)?;
        if let ReflectionProbeResidency::Stream { past_ceiling } =
            select_reflection_probe_residency(requested, &records, residency_usable)
        {
            container.settle_section(id, layout.tiles_start());
            let entry = container
                .metadata()
                .find_section(id)
                .expect("a section with a validated length is in the table");
            let source = ReflectionProbeStreamSource {
                file: Arc::clone(file),
                section_offset: entry.offset,
                layout,
                past_ceiling,
                content_tag: content_tag(container, &prefix),
            };
            log::info!(
                "[PRL] Reflection probe residency: stream, records only ({} B prefix of a {} B \
                 section; tiles read on demand)",
                layout.tiles_start(),
                section_len,
            );
            return Ok(DecodedReflectionProbes {
                section: Some(records),
                mode: ReflectionProbeStreamingMode::Stream,
                stream: Some(Arc::new(source)),
            });
        }
    }
    let Some(data) = container.read_section(id)? else {
        return Ok(DecodedReflectionProbes {
            section: None,
            mode: ReflectionProbeStreamingMode::AllResident,
            stream: None,
        });
    };
    let section = ReflectionProbesSection::from_bytes(&data)
        .map_err(|err| crate::prl_loader::section_validation_from_error("ReflectionProbes", err))?;
    drop(data);
    check(&section)?;
    if matches!(
        select_reflection_probe_residency(requested, &section, residency_usable),
        ReflectionProbeResidency::Stream { .. }
    ) {
        log::warn!(
            "[PRL] Reflection probes would stream, but the level was not read through a \
             retained file; they load all-resident"
        );
    }
    Ok(DecodedReflectionProbes {
        section: Some(section),
        mode: ReflectionProbeStreamingMode::AllResident,
        stream: None,
    })
}

/// The records prefix, read positionally: the header, then exactly the
/// records, bindings and relation it names, never a tile byte. `None` when
/// the header is shorter than a version-4 header, so the whole decode names
/// the fault.
#[allow(clippy::type_complexity)]
fn decode_records_prefix(
    container: &PrlContainer,
    section_len: u64,
) -> Result<Option<(ReflectionProbesSection, ReflectionProbeTileLayout, Vec<u8>)>, PrlLoadError> {
    let id = SectionId::ReflectionProbes as u32;
    let invalid = |err| crate::prl_loader::section_validation_from_error("ReflectionProbes", err);
    let Some(header) = container.section_prefix(id, REFLECTION_PROBE_HEADER_BYTES as u64)? else {
        return Ok(None);
    };
    if header.len() < REFLECTION_PROBE_HEADER_BYTES {
        return Ok(None);
    }
    // The version is checked before any count is trusted.
    if u16::from_le_bytes([header[0], header[1]])
        != postretro_level_format::reflection_probes::REFLECTION_PROBES_VERSION
    {
        return Ok(None);
    }
    let prefix_len = ReflectionProbesSection::records_prefix_len(&header).map_err(invalid)?;
    if prefix_len > section_len {
        return Err(crate::prl_loader::section_validation_from_error(
            "ReflectionProbes",
            format!("records prefix of {prefix_len} B passes the {section_len} B section"),
        ));
    }
    // The rest of the prefix after the header already in hand, so every
    // prefix byte is read once.
    let entry = container
        .metadata()
        .find_section(id)
        .expect("the section is in the table");
    let file = container
        .retained_file()
        .expect("the records prefix is read only through a retained file");
    let mut prefix = header.into_owned();
    prefix.extend(read_vec_at(
        file,
        entry.offset + REFLECTION_PROBE_HEADER_BYTES as u64,
        prefix_len - REFLECTION_PROBE_HEADER_BYTES as u64,
        "id-54 records prefix",
    )?);
    let (records, layout) =
        ReflectionProbesSection::from_records_prefix(&prefix, section_len).map_err(invalid)?;
    Ok(Some((records, layout, prefix)))
}

fn content_tag(container: &PrlContainer, prefix: &[u8]) -> [u8; 32] {
    let meta = container.metadata();
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"postretro.reflection-probe-stream.v1\0");
    hasher.update(&postretro_level_format::MAGIC);
    hasher.update(&meta.header.version.to_le_bytes());
    for entry in &meta.sections {
        hasher.update(&entry.section_id.to_le_bytes());
        hasher.update(&entry.offset.to_le_bytes());
        hasher.update(&entry.size.to_le_bytes());
        hasher.update(&entry.version.to_le_bytes());
    }
    hasher.update(&(prefix.len() as u64).to_le_bytes());
    hasher.update(prefix);
    *hasher.finalize().as_bytes()
}

fn stream_error(message: String) -> PrlLoadError {
    PrlLoadError::SectionValidation {
        section: "reflection probe streaming",
        message,
    }
}

#[cfg(test)]
#[path = "reflection_probe_stream_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "reflection_probe_mode_load_tests.rs"]
mod mode_load_tests;
