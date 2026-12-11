// Which probes an all-resident load installs per class, and the pool it sizes.
// See: context/lib/resource_management.md §5.3

use postretro_level_format::reflection_probes::{
    ReflectionProbeClass, ReflectionProbesSection, WATER_PROBE_CEILING, WORLD_PROBE_CEILING,
    all_resident_pool_slots,
};

/// One class's all-resident pool: its slots and the probes it installs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllResidentPlan {
    /// The pool's slots: the class's probes, within its ceiling.
    pub slots: usize,
    /// Level probe ids to install, in record order, at most `slots`.
    pub installs: Vec<u32>,
    /// The class's probe count when it passes the ceiling. The loader
    /// streams such a level whenever its id 51 is usable, so this holds only
    /// for an all-resident load forced past the ceiling (the mode override,
    /// no usable id 51, or a hand-built section): the first `ceiling` probes
    /// of the class in record order install and the rest stay non-resident,
    /// drawing as unbound.
    pub past_ceiling: Option<usize>,
}

/// The class's slot ceiling.
pub fn class_ceiling(class: ReflectionProbeClass) -> usize {
    match class {
        ReflectionProbeClass::Water => WATER_PROBE_CEILING,
        ReflectionProbeClass::World => WORLD_PROBE_CEILING,
    }
}

/// `class`'s all-resident plan over `section`: a probe belongs to a class
/// when it holds a tile there, so a probe binding water and world faces
/// installs in both pools.
pub fn all_resident_plan(
    section: &ReflectionProbesSection,
    class: ReflectionProbeClass,
) -> AllResidentPlan {
    let ceiling = class_ceiling(class);
    let members: Vec<u32> = (0u32..)
        .zip(&section.probes)
        .filter(|(_, probe)| probe.tile(class).is_some())
        .map(|(id, _)| id)
        .collect();
    let slots = all_resident_pool_slots(members.len(), ceiling);
    AllResidentPlan {
        slots,
        past_ceiling: (members.len() > ceiling).then_some(members.len()),
        installs: members.into_iter().take(slots).collect(),
    }
}
