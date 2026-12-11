// A streamed pool's slot count per class: the one answer the renderer allocates and the probe controller admits against.
// See: context/lib/resource_management.md §5.3

use postretro_level_format::reflection_probes::{
    ReflectionProbeClass, ReflectionProbesSection, stream_pool_slots,
};

use super::class_ceiling;
use crate::fluid_surface::reflection::probe_class_layout_usable;

/// `class`'s streamed pool slots over `section`: its compiled bound plus the
/// shared margin, within its ceiling and its probe count; 0 when the class's
/// tile layout cannot be pooled ([`probe_class_layout_usable`]), so its
/// probes are never demanded or read, its faces draw unbound, and the other
/// class streams unaffected.
pub fn stream_class_slots(section: &ReflectionProbesSection, class: ReflectionProbeClass) -> usize {
    if !probe_class_layout_usable(section, class) {
        return 0;
    }
    let bound = match class {
        ReflectionProbeClass::Water => section.water_pool_bound,
        ReflectionProbeClass::World => section.world_pool_bound,
    };
    stream_pool_slots(bound, class_ceiling(class), section.tile_count(class))
}
