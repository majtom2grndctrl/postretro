// The reflection-probe pools as the Build Summary names them: each class's compiled bound and the bytes its pool allocates at the authored tile, from the same sizing the runtime allocates with.
// See: context/lib/resource_management.md §5.3 · build_pipeline.md §PRL section IDs (id 54)

use postretro_level_format::reflection_probes::ReflectionProbeClass::{Water, World};
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_WORLD_FIRST_MIP, ReflectionProbesSection, WATER_PROBE_CEILING,
    WORLD_PROBE_CEILING, all_resident_pool_slots, probe_pool_tile_bytes, stream_pool_slots,
};

/// One class's pool: its probes, compiled bound, slots and bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ClassPool {
    pub probes: usize,
    pub bound: u32,
    pub slots: usize,
    pub bytes: usize,
}

/// What the Build Summary says about the probe pools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProbePoolReport {
    /// The level keeps no probe.
    None,
    /// A usable id 51: each pool sized from its bound plus the margin,
    /// capped at its ceiling and its class's probe count, as stream mode
    /// allocates it.
    Streamed {
        edge: u32,
        water: ClassPool,
        world: ClassPool,
    },
    /// An empty relation and zero bounds (no usable id 51): every probe
    /// resident.
    AllResident {
        edge: u32,
        water: ClassPool,
        world: ClassPool,
    },
}

impl ProbePoolReport {
    /// The report for the section pack writes.
    pub(crate) fn of(section: Option<&ReflectionProbesSection>) -> Self {
        let Some(section) = section else {
            return Self::None;
        };
        let water_probes = section.tile_count(Water);
        let world_probes = section.tile_count(World);
        // The world class stores the authored edge halved per minimum-blur
        // mip; the water class stores it whole.
        let edge = if world_probes > 0 {
            section.world.tile_dimension << REFLECTION_PROBE_WORLD_FIRST_MIP
        } else {
            section.water.tile_dimension
        };
        // The bytes the renderer allocates: a world pool's partly used last
        // 2×2 layer counts whole.
        let pool = |class, probes: usize, bound: u32, slots: usize| ClassPool {
            probes,
            bound,
            slots,
            bytes: probe_pool_tile_bytes(class, slots, edge),
        };
        // The loader's rule, so the report names the mode the level loads in.
        if section.compiled_without_usable_id51() {
            return Self::AllResident {
                edge,
                water: pool(
                    Water,
                    water_probes,
                    0,
                    all_resident_pool_slots(water_probes, WATER_PROBE_CEILING),
                ),
                world: pool(
                    World,
                    world_probes,
                    0,
                    all_resident_pool_slots(world_probes, WORLD_PROBE_CEILING),
                ),
            };
        }
        let (water_bound, world_bound) = (section.water_pool_bound, section.world_pool_bound);
        Self::Streamed {
            edge,
            water: pool(
                Water,
                water_probes,
                water_bound,
                stream_pool_slots(water_bound, WATER_PROBE_CEILING, water_probes),
            ),
            world: pool(
                World,
                world_probes,
                world_bound,
                stream_pool_slots(world_bound, WORLD_PROBE_CEILING, world_probes),
            ),
        }
    }

    /// The Build Summary block.
    pub(crate) fn lines(&self) -> Vec<String> {
        match self {
            Self::None => Vec::new(),
            Self::Streamed { edge, water, world } => vec![format!(
                "Reflection probe pool memory: {} at {edge}² tiles, each class sized from its \
                 worst camera cell: water bound {} of {} probe(s), {} slot(s), {}; world-face \
                 bound {} of {} probe(s), {} slot(s), {}",
                mib(water.bytes + world.bytes),
                water.bound,
                water.probes,
                water.slots,
                mib(water.bytes),
                world.bound,
                world.probes,
                world.slots,
                mib(world.bytes),
            )],
            Self::AllResident { edge, water, world } => vec![format!(
                "Reflection probe pool memory: {} at {edge}² tiles, every probe resident \
                 (no usable portals): water {} slot(s), {}; world-face {} slot(s), {}",
                mib(water.bytes + world.bytes),
                water.slots,
                mib(water.bytes),
                world.slots,
                mib(world.bytes),
            )],
        }
    }
}

fn mib(bytes: usize) -> String {
    format!("{:.2} MiB ({bytes} B)", bytes as f64 / (1024.0 * 1024.0))
}

#[cfg(test)]
#[path = "pool_report_tests.rs"]
mod tests;
