//! Whether a level's reflection probes stream or load all-resident.
//! See: context/lib/rendering_pipeline.md §4 (Planned reflection-probe residency)

use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_format::reflection_probes::ReflectionProbesSection;
use postretro_level_loader::{
    ReflectionProbeResidency, ReflectionProbeStreamingMode, select_reflection_probe_residency,
};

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

/// The session's view of the loader's one residency rule
/// (`postretro_level_loader::select_reflection_probe_residency`), which chose
/// the level's residency at load: a level without a usable id 51 (its section
/// carries an empty relation and zero bounds, or the runtime has no id 51 for
/// its cells) loads all-resident in either mode, since its compile kept the
/// level-wide cap; otherwise `stream` streams, and `all-resident` loads
/// all-resident unless a class passes its ceiling.
pub(crate) fn choose_probe_residency(
    requested: ReflectionProbeStreamingMode,
    section: &ReflectionProbesSection,
    residency_set: Option<&CellResidencySetSection>,
    cell_count: usize,
) -> ProbeResidencyChoice {
    let usable = residency_set.is_some_and(|set| set.is_usable(cell_count));
    match select_reflection_probe_residency(requested, section, usable) {
        ReflectionProbeResidency::AllResident => ProbeResidencyChoice::AllResident,
        ReflectionProbeResidency::Stream {
            past_ceiling: [water, world],
        } => ProbeResidencyChoice::Stream {
            past_ceiling: PerClass { water, world },
        },
    }
}
