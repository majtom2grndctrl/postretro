// Fluid reflection probe gate: whether the renderer can install a section 54, the one answer every probe consumer reads.
// See: context/lib/rendering_pipeline.md §7.3a · context/lib/resource_management.md §5

use postretro_level_format::lightmap::{IRRADIANCE_FORMAT_BC6H, IRRADIANCE_FORMAT_RGBA16F};
use postretro_level_format::reflection_probes::{
    MAX_REFLECTION_PROBES, REFLECTION_PROBE_TILE_BORDER, ReflectionProbesSection,
    reflection_probe_colour_chain_bytes, reflection_probe_distance_tile_bytes,
};

/// Smallest and largest tile dimension the section 54 decoder accepts:
/// one 4×4 block, and level-format's bound (private there; a test pins this
/// copy to the decoder's refusals). Packing-only.
pub(super) const FLUID_PROBE_MIN_TILE_DIMENSION: u32 = 4;
pub(super) const FLUID_PROBE_MAX_TILE_DIMENSION: u32 = 1024;

/// Whether the probe array can upload `section`'s colour tiles: BC6H or
/// RGBA16F (the header check holds every dimension to whole 4×4 blocks).
fn probe_tile_format_usable(section: &ReflectionProbesSection) -> bool {
    matches!(
        section.atlas_format,
        IRRADIANCE_FORMAT_BC6H | IRRADIANCE_FORMAT_RGBA16F
    )
}

/// Whether `section`'s tile header is one the decoder accepts and the
/// shader can map: a dimension of whole 4×4 blocks in the decoder's range,
/// whatever the colour format, and the octahedral border, so the tile keeps
/// an interior to map directions onto.
fn probe_tile_header_usable(section: &ReflectionProbesSection) -> bool {
    (FLUID_PROBE_MIN_TILE_DIMENSION..=FLUID_PROBE_MAX_TILE_DIMENSION)
        .contains(&section.tile_dimension)
        && section.tile_dimension.is_multiple_of(4)
        && section.tile_border == REFLECTION_PROBE_TILE_BORDER
}

/// Whether every probe names its own array layer, below the probe count:
/// each layer is one probe's tile in the arrays install builds. At most
/// [`MAX_REFLECTION_PROBES`] probes, checked first; no allocation.
fn probe_layers_distinct(section: &ReflectionProbesSection) -> bool {
    let mut taken = [false; MAX_REFLECTION_PROBES];
    let count = section.probes.len();
    section.probes.iter().all(|probe| {
        let layer = probe.layer as usize;
        layer < count && !std::mem::replace(&mut taken[layer], true)
    })
}

/// Whether the renderer can install `section`'s probes: some probe, no more
/// than the cap, a tile dimension and border the decoder accepts, every
/// probe on its own layer below the probe count, a colour format the probe
/// array uploads, and colour and distance payloads of exactly one tile per
/// probe, the colour tile with its whole mip chain. The loader already
/// refuses anything else; a hand-built section past it reflects nothing
/// rather than overrunning the table or failing texture creation. Every consumer reads this one answer (the table, the
/// probe indices, the draw predicate's bound face, and the renderer's
/// install), so no face draws or samples a probe that is not there.
pub fn usable_probe_section(
    section: Option<&ReflectionProbesSection>,
) -> Option<&ReflectionProbesSection> {
    section.filter(|section| {
        let probes = section.probes.len();
        probes > 0
            && probes <= MAX_REFLECTION_PROBES
            && probe_tile_header_usable(section)
            && probe_layers_distinct(section)
            && probe_tile_format_usable(section)
            && reflection_probe_colour_chain_bytes(
                section.atlas_format,
                section.tile_dimension,
                section.colour_mip_count,
            )
            .is_some_and(|bytes| bytes * probes == section.tiles.len())
            && reflection_probe_distance_tile_bytes(section.distance_format, section.tile_dimension)
                .is_some_and(|bytes| bytes * probes == section.distances.len())
    })
}
