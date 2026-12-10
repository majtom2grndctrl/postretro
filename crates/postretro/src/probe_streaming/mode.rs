//! Whether a level's reflection probes stream or load all-resident.
//! See: context/lib/rendering_pipeline.md §4 (Planned reflection-probe residency)

use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_format::reflection_probes::{
    ReflectionProbeClass, ReflectionProbesSection, WATER_PROBE_CEILING, WORLD_PROBE_CEILING,
};
use postretro_level_loader::ReflectionProbeStreamingMode;

use super::tables::PerClass;

/// How the session installs a level's probes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProbeResidencyChoice {
    /// Every probe of each class installs at level install; no controller.
    AllResident,
    /// Pools at their streamed size, filled by the probe controller.
    Stream {
        /// `all-resident` was asked for but a class passes its ceiling: the
        /// session warns, naming each class's count, and streams both pools.
        /// Zero for a class within its ceiling.
        past_ceiling: PerClass<usize>,
    },
}

/// The session's one choice. A level without a usable id 51 (its section
/// carries an empty relation and zero bounds, or the runtime has no id 51
/// for its cells) loads all-resident in either mode: the compiler kept the
/// level-wide cap, so every class fits its ceiling. Otherwise `stream`
/// streams, and `all-resident` loads all-resident unless a class passes its
/// ceiling.
pub(crate) fn choose_probe_residency(
    requested: ReflectionProbeStreamingMode,
    section: &ReflectionProbesSection,
    residency_set: Option<&CellResidencySetSection>,
    cell_count: usize,
) -> ProbeResidencyChoice {
    let streamable = !(section.relation.is_empty()
        && section.water_pool_bound == 0
        && section.world_pool_bound == 0)
        && residency_set.is_some_and(|set| set.is_usable(cell_count));
    if !streamable {
        return ProbeResidencyChoice::AllResident;
    }
    match requested {
        ReflectionProbeStreamingMode::Stream => ProbeResidencyChoice::Stream {
            past_ceiling: PerClass::default(),
        },
        ReflectionProbeStreamingMode::AllResident => {
            let past = |class, ceiling| {
                let count = section.tile_count(class);
                if count > ceiling { count } else { 0 }
            };
            let past_ceiling = PerClass {
                water: past(ReflectionProbeClass::Water, WATER_PROBE_CEILING),
                world: past(ReflectionProbeClass::World, WORLD_PROBE_CEILING),
            };
            if past_ceiling == PerClass::default() {
                ProbeResidencyChoice::AllResident
            } else {
                ProbeResidencyChoice::Stream { past_ceiling }
            }
        }
    }
}
