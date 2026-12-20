//! Reflection-probe pools, wgpu-free: each class's slots, the flat level-id →
//! slot map readers resolve in their vertex stage, the ordered writes an
//! install or eviction issues, the install fade each entry's install time
//! drives, the world pool's 2×2 tile placement, which probes an all-resident
//! load installs, and a streamed pool's slots.
//! See: context/lib/resource_management.md §5.3 · context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency; Reflection-probe residency), §7.3a

mod all_resident;
mod fade;
mod placement;
mod slots;
mod stream_slots;

pub use all_resident::{AllResidentPlan, all_resident_plan, class_ceiling};
pub use fade::{
    PROBE_INSTALL_SETTLED_TIME, ProbeInstallMode, REFLECTION_PROBE_FADE_RATE,
    REFLECTION_PROBE_FADE_SECONDS, probe_install_fade, resolve_probe_fade,
};
pub use placement::{
    PROBE_TAP_SNAP, WORLD_SLOTS_PER_LAYER, snapped_tile_texel, world_layer_edge, world_pool_layers,
    world_slot_layer, world_slot_origin, world_slot_position, world_slot_uv,
    world_tiles_block_aligned,
};
pub use slots::{
    PROBE_SLOT_ENTRY_BYTES, PROBE_SLOT_MASK, PROBE_SLOT_NON_RESIDENT, PROBE_SLOT_RESIDENT,
    ProbeEviction, ProbePlacement, ProbePlacements, ProbePoolBatch, ProbePoolWrite, ProbeSlotEntry,
    ProbeSlotMap, probe_slot_entry, resolve_probe_slot,
};
pub use stream_slots::stream_class_slots;

#[cfg(test)]
mod landing_tests;
#[cfg(test)]
mod tests;
