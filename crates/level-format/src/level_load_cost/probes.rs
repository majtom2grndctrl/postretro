//! The reflection-probe pools at their whole-map bound. A seam window never
//! resizes them.

use crate::reflection_probes::{
    REFLECTION_PROBE_LOBE_COUNT, ReflectionProbeClass, ReflectionProbesSection,
    WATER_PROBE_CEILING, WORLD_PROBE_CEILING, WORLD_PROBE_TILES_PER_LAYER, all_resident_pool_slots,
    probe_pool_layers, stream_pool_slots,
};

pub const PROBE_TABLE_HEADER_BYTES: u64 = 32;
/// One slot's row in its class's light-share table.
pub const PROBE_TABLE_ROW_BYTES: u64 = 240;
/// One slot's live-lighting sums, a `vec4` for each lobe.
pub const PROBE_SUMS_BYTES: u64 = REFLECTION_PROBE_LOBE_COUNT as u64 * 16;
/// One level probe's entry in a class's slot map.
pub const PROBE_MAP_ENTRY_BYTES: u64 = 8;
/// The 1×1 RGBA16F colour and R16F distance arrays a class with no slot binds.
const DUMMY_ARRAY_BYTES: u64 = 8 + 2;

/// 0 for a section that binds no face, which the runtime builds nothing for.
pub(super) fn bytes(section: &ReflectionProbesSection) -> u64 {
    if section.probes.is_empty()
        || (section.fluid_bindings.is_empty() && section.world_bindings.is_empty())
    {
        return 0;
    }
    ReflectionProbeClass::ALL
        .into_iter()
        .map(|class| class_bytes(section, class))
        .sum()
}

fn class_bytes(section: &ReflectionProbesSection, class: ReflectionProbeClass) -> u64 {
    let (bound, ceiling) = match class {
        ReflectionProbeClass::Water => (section.water_pool_bound, WATER_PROBE_CEILING),
        ReflectionProbeClass::World => (section.world_pool_bound, WORLD_PROBE_CEILING),
    };
    let count = section.tile_count(class);
    let slots = if section.compiled_without_usable_id51() {
        all_resident_pool_slots(count, ceiling)
    } else {
        stream_pool_slots(bound, ceiling, count)
    };
    // Water's table and sums are one uniform each, laid out at the ceiling.
    let rows = match class {
        ReflectionProbeClass::Water => WATER_PROBE_CEILING,
        ReflectionProbeClass::World => slots.max(1),
    } as u64;
    array_bytes(section, class, slots)
        + PROBE_TABLE_HEADER_BYTES
        + rows * (PROBE_TABLE_ROW_BYTES + PROBE_SUMS_BYTES)
        + section.probes.len() as u64 * PROBE_MAP_ENTRY_BYTES
}

/// The colour and distance arrays, in the section's own format and mips.
fn array_bytes(
    section: &ReflectionProbesSection,
    class: ReflectionProbeClass,
    slots: usize,
) -> u64 {
    let tiles = section.class_tiles(class);
    let slot_bytes = tiles
        .colour_chain_bytes(section.atlas_format)
        .zip(tiles.distance_tile_bytes(section.distance_format))
        .map(|(colour, distance)| (colour + distance) as u64);
    match slot_bytes {
        Some(slot_bytes) if slots > 0 => {
            let places = match class {
                ReflectionProbeClass::Water => 1,
                ReflectionProbeClass::World => WORLD_PROBE_TILES_PER_LAYER,
            };
            (probe_pool_layers(class, slots) * places) as u64 * slot_bytes
        }
        _ => DUMMY_ARRAY_BYTES,
    }
}
