// Reflection-probe pools: each class's slot ceiling, the level-wide cap a level without a usable id 51 keeps, and what a pool allocates and costs. One source, so the compiler reports the bytes the runtime allocates.
// See: context/lib/resource_management.md §5.3

use super::{
    REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1, REFLECTION_PROBE_WORLD_FIRST_MIP,
    ReflectionProbeClass, reflection_probe_colour_chain_bytes,
    reflection_probe_distance_tile_bytes, reflection_probe_full_colour_mip_count,
    reflection_probe_tile_bytes,
};
use crate::lightmap_pool::PoolMargin;
use crate::prm::PORTABLE_MAX_TEXTURE_ARRAY_LAYERS;

/// The compiler's level-wide fallback probe cap, the old whole-resident
/// limit: one array's portable layers. A level without a usable id 51 keeps
/// within it, and loads all-resident. Readers index by pool slot, so a level
/// with a usable id 51 is not bound by it.
pub const LEVEL_PROBE_CAP: usize = PORTABLE_MAX_TEXTURE_ARRAY_LAYERS as usize;

/// Water slots a pool may hold: one tile per layer of one array.
pub const WATER_PROBE_CEILING: usize = PORTABLE_MAX_TEXTURE_ARRAY_LAYERS as usize;

/// World-face tiles per array layer: a 2×2 grid at the halved edge.
pub const WORLD_PROBE_TILES_PER_LAYER: usize = 4;

/// World-face slots a pool may hold: four tiles per layer of one array
/// (owner, 2026-12-09 capacity checkpoint).
pub const WORLD_PROBE_CEILING: usize =
    WORLD_PROBE_TILES_PER_LAYER * PORTABLE_MAX_TEXTURE_ARRAY_LAYERS as usize;

// A level without a usable id 51 keeps the level cap and loads all-resident,
// so each class's ceiling holds at least that many probes.
const _: () = assert!(WATER_PROBE_CEILING >= LEVEL_PROBE_CAP);
const _: () = assert!(WORLD_PROBE_CEILING >= LEVEL_PROBE_CAP);

/// What a streamed pool holds over its compiled bound: drawn demand the bound
/// does not model, and band probes. The lightmap's ratio without its byte
/// floor, which fixed-size slots do not need.
pub const PROBE_POOL_MARGIN: PoolMargin = PoolMargin {
    numerator: 5,
    denominator: 4,
};

/// A streamed pool's slots: its compiled `bound` plus the margin, capped at
/// the class's `ceiling` and at `class_count`, the class's probes in the
/// level. A class with no probes has no pool.
pub fn stream_pool_slots(bound: u32, ceiling: usize, class_count: usize) -> usize {
    (PROBE_POOL_MARGIN.of(bound) as usize)
        .min(ceiling)
        .min(class_count)
}

/// An all-resident pool's slots: every probe of the class, within its
/// ceiling. A class past its ceiling streams instead.
pub fn all_resident_pool_slots(class_count: usize, ceiling: usize) -> usize {
    class_count.min(ceiling)
}

/// One water slot at the `authored_edge` (border included): the BC6H colour
/// mip 0 and the R16F distance tile, both at that edge.
pub fn water_probe_slot_bytes(authored_edge: u32) -> usize {
    reflection_probe_tile_bytes(super::IRRADIANCE_FORMAT_BC6H, authored_edge)
        .expect("BC6H is a known format")
        + distance_bytes(authored_edge)
}

/// One world-face slot for an `authored_edge` capture: the edge halved per
/// minimum-blur mip, its BC6H chain to one block with each mip's own border,
/// and the R16F distance tile at the halved edge.
pub fn world_probe_slot_bytes(authored_edge: u32) -> usize {
    let edge = authored_edge >> REFLECTION_PROBE_WORLD_FIRST_MIP;
    reflection_probe_colour_chain_bytes(
        super::IRRADIANCE_FORMAT_BC6H,
        edge,
        reflection_probe_full_colour_mip_count(edge),
    )
    .expect("a whole chain of an authored edge")
        + distance_bytes(edge)
}

/// Array layers a `class` pool of `slots` slots takes: one water tile per
/// layer, four world tiles per layer, so a world pool rounds up to whole 2×2
/// layers.
pub fn probe_pool_layers(class: ReflectionProbeClass, slots: usize) -> usize {
    match class {
        ReflectionProbeClass::Water => slots,
        ReflectionProbeClass::World => slots.div_ceil(WORLD_PROBE_TILES_PER_LAYER),
    }
}

/// The colour and distance array bytes a `class` pool of `slots` slots
/// allocates for an `authored_edge` capture: every tile place in every layer
/// it takes, a world pool's partly used last layer whole. The Build Summary
/// reports these bytes and the renderer allocates them; the slots the pool
/// admits stay `slots`.
pub fn probe_pool_tile_bytes(
    class: ReflectionProbeClass,
    slots: usize,
    authored_edge: u32,
) -> usize {
    if slots == 0 {
        return 0;
    }
    match class {
        ReflectionProbeClass::Water => slots * water_probe_slot_bytes(authored_edge),
        ReflectionProbeClass::World => {
            probe_pool_layers(class, slots)
                * WORLD_PROBE_TILES_PER_LAYER
                * world_probe_slot_bytes(authored_edge)
        }
    }
}

fn distance_bytes(edge: u32) -> usize {
    reflection_probe_distance_tile_bytes(REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1, edge)
        .expect("the f16 inverse-L1 format is known")
}

#[cfg(test)]
#[path = "pool_tests.rs"]
mod tests;
