// Fluid reflection probe gate: whether a section 54's records and bindings are ones every probe consumer can read, and whether one class's tiles are ones its pool can install.
// See: context/lib/rendering_pipeline.md §7.3a · context/lib/resource_management.md §5.3

use postretro_level_format::lightmap::{IRRADIANCE_FORMAT_BC6H, IRRADIANCE_FORMAT_RGBA16F};
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_TILE_BORDER, ReflectionProbeClass, ReflectionProbesSection,
};

use crate::reflection_probe_pool::world_tiles_block_aligned;

/// Smallest and largest tile dimension the section 54 decoder accepts:
/// one 4×4 block, and level-format's bound (private there; a test pins this
/// copy to the decoder's refusals). Packing-only.
pub(super) const FLUID_PROBE_MIN_TILE_DIMENSION: u32 = 4;
pub(super) const FLUID_PROBE_MAX_TILE_DIMENSION: u32 = 1024;

/// Whether each probe holding a tile in `class` names its own index below
/// the class's tile count: one record per tile, so a tile reads by offset
/// arithmetic. Reads records alone, never tile bytes.
fn class_indices_distinct(section: &ReflectionProbesSection, class: ReflectionProbeClass) -> bool {
    let count = section.tile_count(class);
    let mut taken = vec![false; count];
    section.probes.iter().all(|probe| match probe.tile(class) {
        Some(tile) => taken
            .get_mut(tile as usize)
            .is_some_and(|taken| !std::mem::replace(taken, true)),
        None => true,
    })
}

/// Whether every binding naming a probe names one holding a tile in its
/// reader's class: fluid faces read the water class, world faces the
/// world-face class. A binding past the probe count binds nothing, as each
/// consumer skips it.
fn bindings_hold_their_class(section: &ReflectionProbesSection) -> bool {
    let holds = |probe: u32, class| {
        section
            .probes
            .get(probe as usize)
            .is_none_or(|probe| probe.tile(class).is_some())
    };
    section
        .fluid_bindings
        .iter()
        .all(|binding| holds(binding.probe, ReflectionProbeClass::Water))
        && section
            .world_bindings
            .iter()
            .all(|binding| holds(binding.probe, ReflectionProbeClass::World))
}

/// Whether `section`'s records and bindings are readable: some probe, each
/// class's tile indices one per record below its tile count, and every
/// binding naming a probe with a tile in its reader's class. No probe-count
/// limit and no tile byte: readers address a probe by level id and resolve
/// its slot through the pool's map, so any count is readable, and each
/// pool's install checks its own class's tiles
/// ([`probe_class_tiles_usable`]). The loader already refuses anything else;
/// a hand-built section past it reflects nothing. Every consumer of
/// bindings reads this one answer (the fluid probe-index stream, the draw
/// predicate's bound face, planar candidacy, the overlay's world probe
/// stream, and the renderer's pool build), so no face binds a probe whose
/// record is not there.
pub fn usable_probe_section(
    section: Option<&ReflectionProbesSection>,
) -> Option<&ReflectionProbesSection> {
    section.filter(|section| {
        !section.probes.is_empty()
            && ReflectionProbeClass::ALL
                .iter()
                .all(|&class| class_indices_distinct(section, class))
            && bindings_hold_their_class(section)
    })
}

/// Whether `class`'s pool can install `section`'s tiles of that class: its
/// layout ([`probe_class_layout_usable`]) and colour and distance regions of
/// exactly one tile per probe of the class, each colour tile with its whole
/// mip chain; with no tile, empty regions. A class whose tiles fail installs
/// no probe: its faces draw as unbound. No allocation.
pub fn probe_class_tiles_usable(
    section: &ReflectionProbesSection,
    class: ReflectionProbeClass,
) -> bool {
    let tiles = section.class_tiles(class);
    let count = section.tile_count(class);
    if count == 0 {
        return tiles.colour.is_empty() && tiles.distances.is_empty();
    }
    probe_class_layout_usable(section, class)
        && tiles
            .colour_chain_bytes(section.atlas_format)
            .is_some_and(|bytes| bytes * count == tiles.colour.len())
        && tiles
            .distance_tile_bytes(section.distance_format)
            .is_some_and(|bytes| bytes * count == tiles.distances.len())
}

/// Whether `class`'s pool can hold `section`'s tiles of that class, read
/// from the header alone, as a streamed level's pool is built before any
/// tile is read: the octahedral border, a colour format the probe arrays
/// upload (BC6H or RGBA16F), a dimension of whole 4×4 blocks in the decoder's
/// range (so the tile keeps an interior to map directions onto), a whole
/// colour chain and a known distance format. The world class's tiles also
/// land on whole blocks in its 2×2 layer at every mip. True for a class with
/// no tile, which needs no pool.
pub fn probe_class_layout_usable(
    section: &ReflectionProbesSection,
    class: ReflectionProbeClass,
) -> bool {
    let tiles = section.class_tiles(class);
    if section.tile_count(class) == 0 {
        return true;
    }
    section.tile_border == REFLECTION_PROBE_TILE_BORDER
        && matches!(
            section.atlas_format,
            IRRADIANCE_FORMAT_BC6H | IRRADIANCE_FORMAT_RGBA16F
        )
        && (FLUID_PROBE_MIN_TILE_DIMENSION..=FLUID_PROBE_MAX_TILE_DIMENSION)
            .contains(&tiles.tile_dimension)
        && tiles.tile_dimension.is_multiple_of(4)
        && tiles.colour_chain_bytes(section.atlas_format).is_some()
        && tiles.distance_tile_bytes(section.distance_format).is_some()
        && (class == ReflectionProbeClass::Water
            || world_tiles_block_aligned(tiles.tile_dimension, tiles.colour_mip_count))
}
