// A probe pool's GPU labels and memory-ledger row names, per class.
// See: context/lib/resource_management.md §5.3

use postretro_level_format::reflection_probes::ReflectionProbeClass;

use crate::render::reflection_probe_residency::{
    REFLECTION_PROBE_COLOUR, REFLECTION_PROBE_DISTANCE, REFLECTION_PROBE_SHARE_TABLE,
    REFLECTION_PROBE_SLOT_MAP, REFLECTION_PROBE_SUMS, REFLECTION_PROBE_WORLD_COLOUR,
    REFLECTION_PROBE_WORLD_DISTANCE, REFLECTION_PROBE_WORLD_SHARE_TABLE,
    REFLECTION_PROBE_WORLD_SLOT_MAP, REFLECTION_PROBE_WORLD_SUMS,
};

/// A pool's ledger rows.
pub(super) struct ClassRows {
    pub colour: &'static str,
    pub distance: &'static str,
    pub table: &'static str,
    pub sums: &'static str,
    pub map: &'static str,
}

/// A pool's GPU labels and ledger rows.
pub(super) struct ClassLabels {
    pub colour: &'static str,
    pub distance: &'static str,
    pub colour_dummy: &'static str,
    pub distance_dummy: &'static str,
    pub table: &'static str,
    pub sums: &'static str,
    pub map: &'static str,
    pub sums_group: &'static str,
    pub rows: ClassRows,
}

impl ClassLabels {
    pub fn of(class: ReflectionProbeClass) -> Self {
        match class {
            ReflectionProbeClass::Water => Self {
                colour: "Reflection Probe Water Array",
                distance: "Reflection Probe Water Distance Array",
                colour_dummy: "Reflection Probe Water Array Dummy",
                distance_dummy: "Reflection Probe Water Distance Array Dummy",
                table: "Reflection Probe Water Table",
                sums: "Reflection Probe Water Sums",
                map: "Reflection Probe Water Slot Map",
                sums_group: "Reflection Probe Water Sums Pass Bind Group",
                rows: ClassRows {
                    colour: REFLECTION_PROBE_COLOUR,
                    distance: REFLECTION_PROBE_DISTANCE,
                    table: REFLECTION_PROBE_SHARE_TABLE,
                    sums: REFLECTION_PROBE_SUMS,
                    map: REFLECTION_PROBE_SLOT_MAP,
                },
            },
            ReflectionProbeClass::World => Self {
                colour: "Reflection Probe World Array",
                distance: "Reflection Probe World Distance Array",
                colour_dummy: "Reflection Probe World Array Dummy",
                distance_dummy: "Reflection Probe World Distance Array Dummy",
                table: "Reflection Probe World Table",
                sums: "Reflection Probe World Sums",
                map: "Reflection Probe World Slot Map",
                sums_group: "Reflection Probe World Sums Pass Bind Group",
                rows: ClassRows {
                    colour: REFLECTION_PROBE_WORLD_COLOUR,
                    distance: REFLECTION_PROBE_WORLD_DISTANCE,
                    table: REFLECTION_PROBE_WORLD_SHARE_TABLE,
                    sums: REFLECTION_PROBE_WORLD_SUMS,
                    map: REFLECTION_PROBE_WORLD_SLOT_MAP,
                },
            },
        }
    }
}
