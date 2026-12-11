// The level-id → slot resolve every reflection probe reader runs in its
// vertex stage: the face's level probe id, from its binding stream, to the
// slot holding that probe in the reader's pool, or to no probe while it is
// not resident. The fragment then reads a non-resident face exactly as an
// unbound one, so the reflecting gate drops its whole stack. The same entry
// carries the probe's install time, from which the reflecting readers'
// vertex stages take its install fade. The composing shader declares
// `reflection_probe_slots`, its pool's map, VERTEX-only;
// fluid_reflection_ray.wgsl supplies FLUID_REFLECTION_NO_PROBE.
// IP rule (owner review to change, rendering_pipeline.md §7.3a): the map is
// flat, keyed by level probe id and read from the face's binding alone,
// never from a position.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency), §7.3a

// One level probe's map entry. Mirrors render-cpu
// `reflection_probe_pool::ProbeSlotEntry`.
struct ReflectionProbeSlotEntry {
    // RESIDENT | slot, or 0.
    slot: u32,
    // The scene-clock time its install fade starts from.
    installed: f32,
};

// A map entry's resident flag, and its slot bits. Mirrors render-cpu
// `reflection_probe_pool::PROBE_SLOT_RESIDENT` and `PROBE_SLOT_MASK`.
const REFLECTION_PROBE_SLOT_RESIDENT: u32 = 0x80000000u;
const REFLECTION_PROBE_SLOT_MASK: u32 = 0x7FFFFFFFu;
// The install fade's slope, 1 / 0.25 s. Mirrors render-cpu
// `reflection_probe_pool::REFLECTION_PROBE_FADE_RATE`.
const REFLECTION_PROBE_FADE_RATE: f32 = 4.0;

// Mirrors render-cpu `reflection_probe_pool::resolve_probe_slot`.
fn reflection_probe_slot(probe: u32) -> u32 {
    if probe >= arrayLength(&reflection_probe_slots) {
        return FLUID_REFLECTION_NO_PROBE;
    }
    let entry = reflection_probe_slots[probe].slot;
    return select(FLUID_REFLECTION_NO_PROBE, entry & REFLECTION_PROBE_SLOT_MASK,
        (entry & REFLECTION_PROBE_SLOT_RESIDENT) != 0u);
}

// The install fade at scene time `time`: 0 on the frame a probe installs in
// play, rising to exactly 1 a fade's duration later, never above; 1 for a
// settled install; 0 for a probe not resident. A weight on the face's whole
// reflection stack, uniform across the face, read from the install time and
// the scene clock alone. Mirrors render-cpu
// `reflection_probe_pool::resolve_probe_fade`.
fn reflection_probe_fade(probe: u32, time: f32) -> f32 {
    if probe >= arrayLength(&reflection_probe_slots) {
        return 0.0;
    }
    let entry = reflection_probe_slots[probe];
    return select(0.0, clamp((time - entry.installed) * REFLECTION_PROBE_FADE_RATE, 0.0, 1.0),
        (entry.slot & REFLECTION_PROBE_SLOT_RESIDENT) != 0u);
}
