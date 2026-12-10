use super::*;

#[test]
fn a_stream_pool_takes_its_bound_plus_the_margin_rounded_up() {
    assert_eq!(stream_pool_slots(4, WATER_PROBE_CEILING, 100), 5);
    // 5/4 of 101 is 126.25: rounded up.
    assert_eq!(stream_pool_slots(101, WATER_PROBE_CEILING, 696), 127);
    assert_eq!(stream_pool_slots(1, WORLD_PROBE_CEILING, 100), 2);
}

#[test]
fn a_stream_pool_never_passes_its_ceiling_or_its_class_count() {
    assert_eq!(stream_pool_slots(250, WATER_PROBE_CEILING, 1000), 256);
    assert_eq!(stream_pool_slots(900, WORLD_PROBE_CEILING, 5000), 1024);
    assert_eq!(stream_pool_slots(88, WORLD_PROBE_CEILING, 90), 90);
}

#[test]
fn a_class_with_no_probes_has_no_pool() {
    assert_eq!(stream_pool_slots(0, WATER_PROBE_CEILING, 0), 0);
    assert_eq!(stream_pool_slots(0, WORLD_PROBE_CEILING, 12), 0);
    assert_eq!(all_resident_pool_slots(0, WORLD_PROBE_CEILING), 0);
}

#[test]
fn an_all_resident_pool_holds_its_class_within_the_ceiling() {
    assert_eq!(all_resident_pool_slots(532, WORLD_PROBE_CEILING), 532);
    assert_eq!(all_resident_pool_slots(696, WATER_PROBE_CEILING), 256);
}

#[test]
fn ceilings_and_the_level_cap_hold_their_pinned_values() {
    // Owner ruling, 2026-12-09: water 256, world 1024 (four tiles per layer);
    // the level-wide cap stays the old 256.
    assert_eq!(WATER_PROBE_CEILING, 256);
    assert_eq!(WORLD_PROBE_CEILING, 1024);
    assert_eq!(LEVEL_PROBE_CAP, 256);
    assert_eq!(
        (PROBE_POOL_MARGIN.numerator, PROBE_POOL_MARGIN.denominator),
        (5, 4)
    );
}

#[test]
fn slot_bytes_follow_the_budget_by_tile_size() {
    // research.md §Budget by tile size: 48 KiB water and ≈14 KiB world at
    // 128; each doubling of the edge quadruples water.
    assert_eq!(water_probe_slot_bytes(128), 48 * 1024);
    // 64² chain to 4²: 4096 + 1024 + 256 + 64 + 16, plus 64² × 2 B.
    assert_eq!(world_probe_slot_bytes(128), 5456 + 8192);
    assert_eq!(
        water_probe_slot_bytes(512),
        16 * water_probe_slot_bytes(128)
    );
    assert!(world_probe_slot_bytes(512) > 15 * world_probe_slot_bytes(128));
}

// AC 9: a world pool allocates whole 2×2 layers, so the bytes the Build
// Summary reports for a slot count off a multiple of four are its layers'
// tiles, not its slots'; water allocates one tile per slot.
#[test]
fn pool_tile_bytes_count_whole_world_layers_and_one_water_tile_per_slot() {
    use ReflectionProbeClass::{Water, World};
    assert_eq!(probe_pool_layers(World, 5), 2);
    assert_eq!(probe_pool_layers(World, 8), 2);
    assert_eq!(probe_pool_layers(Water, 5), 5);
    assert_eq!(
        probe_pool_tile_bytes(World, 5, 128),
        8 * world_probe_slot_bytes(128)
    );
    assert_eq!(
        probe_pool_tile_bytes(World, 8, 128),
        8 * world_probe_slot_bytes(128)
    );
    assert_eq!(
        probe_pool_tile_bytes(Water, 5, 128),
        5 * water_probe_slot_bytes(128)
    );
    assert_eq!(probe_pool_tile_bytes(World, 0, 128), 0);
}
