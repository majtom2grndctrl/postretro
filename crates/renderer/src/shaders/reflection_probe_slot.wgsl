// The level-id → slot resolve every reflection probe reader runs in its
// vertex stage: the face's level probe id, from its binding stream, to the
// slot holding that probe in the reader's pool, or to no probe while it is
// not resident. The fragment then reads a non-resident face exactly as an
// unbound one, so the reflecting gate drops its whole stack. The composing
// shader declares `reflection_probe_slots`, its pool's map, VERTEX-only;
// fluid_reflection_ray.wgsl supplies FLUID_REFLECTION_NO_PROBE.
// IP rule (owner review to change, rendering_pipeline.md §7.3a): the map is
// flat, keyed by level probe id and read from the face's binding alone,
// never from a position.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency), §7.3a

// A map entry's resident flag, and its slot bits. Mirrors render-cpu
// `reflection_probe_pool::PROBE_SLOT_RESIDENT` and `PROBE_SLOT_MASK`.
const REFLECTION_PROBE_SLOT_RESIDENT: u32 = 0x80000000u;
const REFLECTION_PROBE_SLOT_MASK: u32 = 0x7FFFFFFFu;

// Mirrors render-cpu `reflection_probe_pool::resolve_probe_slot`.
fn reflection_probe_slot(probe: u32) -> u32 {
    if probe >= arrayLength(&reflection_probe_slots) {
        return FLUID_REFLECTION_NO_PROBE;
    }
    let entry = reflection_probe_slots[probe];
    return select(FLUID_REFLECTION_NO_PROBE, entry & REFLECTION_PROBE_SLOT_MASK,
        (entry & REFLECTION_PROBE_SLOT_RESIDENT) != 0u);
}
