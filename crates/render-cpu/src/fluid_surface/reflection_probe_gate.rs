// Fluid reflection probe gate: whether the renderer can install a section 54, the one answer every probe consumer reads.
// See: context/lib/rendering_pipeline.md §7.3a · context/lib/resource_management.md §5

use postretro_level_format::lightmap::{IRRADIANCE_FORMAT_BC6H, IRRADIANCE_FORMAT_RGBA16F};
use postretro_level_format::reflection_probes::{
    LEVEL_PROBE_CAP, REFLECTION_PROBE_TILE_BORDER, ReflectionProbeClass, ReflectionProbesSection,
};

/// Smallest and largest tile dimension the section 54 decoder accepts:
/// one 4×4 block, and level-format's bound (private there; a test pins this
/// copy to the decoder's refusals). Packing-only.
pub(super) const FLUID_PROBE_MIN_TILE_DIMENSION: u32 = 4;
pub(super) const FLUID_PROBE_MAX_TILE_DIMENSION: u32 = 1024;

/// Whether the probe arrays can upload `section`'s colour tiles: BC6H or
/// RGBA16F (the header check holds every dimension to whole 4×4 blocks).
fn probe_tile_format_usable(section: &ReflectionProbesSection) -> bool {
    matches!(
        section.atlas_format,
        IRRADIANCE_FORMAT_BC6H | IRRADIANCE_FORMAT_RGBA16F
    )
}

/// Whether `class`'s tiles are ones the decoder accepts and its array can
/// hold: with no tile, empty regions; else a dimension of whole 4×4 blocks in
/// the decoder's range, so the tile keeps an interior to map directions onto,
/// every probe holding a tile naming its own below the class's tile count
/// (each tile is one layer of the class's arrays), and colour and distance
/// regions of exactly one tile per such probe, each colour tile with its
/// whole mip chain. At most [`LEVEL_PROBE_CAP`] probes, checked first; no
/// allocation.
fn class_usable(section: &ReflectionProbesSection, class: ReflectionProbeClass) -> bool {
    let tiles = section.class_tiles(class);
    let count = section.tile_count(class);
    if count == 0 {
        return tiles.colour.is_empty() && tiles.distances.is_empty();
    }
    let mut taken = [false; LEVEL_PROBE_CAP];
    (FLUID_PROBE_MIN_TILE_DIMENSION..=FLUID_PROBE_MAX_TILE_DIMENSION)
        .contains(&tiles.tile_dimension)
        && tiles.tile_dimension.is_multiple_of(4)
        && section.probes.iter().all(|probe| match probe.tile(class) {
            Some(tile) => {
                let tile = tile as usize;
                tile < count && !std::mem::replace(&mut taken[tile], true)
            }
            None => true,
        })
        && tiles
            .colour_chain_bytes(section.atlas_format)
            .is_some_and(|bytes| bytes * count == tiles.colour.len())
        && tiles
            .distance_tile_bytes(section.distance_format)
            .is_some_and(|bytes| bytes * count == tiles.distances.len())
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

/// Whether the renderer can install `section`'s probes: some probe, no more
/// than the level cap readers index within, the octahedral border, a colour
/// format the probe arrays upload, each class usable ([`class_usable`]), and
/// every binding naming a probe with a tile in its reader's class. The loader
/// already refuses anything else; a hand-built section past it reflects
/// nothing rather than overrunning a table or failing texture creation.
/// Every consumer reads this one answer (the tables, the probe indices, the
/// draw predicate's bound face, and the renderer's install), so no face draws
/// or samples a probe that is not there.
pub fn usable_probe_section(
    section: Option<&ReflectionProbesSection>,
) -> Option<&ReflectionProbesSection> {
    section.filter(|section| {
        let probes = section.probes.len();
        probes > 0
            && probes <= LEVEL_PROBE_CAP
            && section.tile_border == REFLECTION_PROBE_TILE_BORDER
            && probe_tile_format_usable(section)
            && ReflectionProbeClass::ALL
                .iter()
                .all(|&class| class_usable(section, class))
            && bindings_hold_their_class(section)
    })
}
