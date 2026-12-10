// The Build Summary's probe pool line: each class's bound and the bytes the runtime's sizing allocates, at 128 and 512.
// See: context/lib/resource_management.md §5.3

use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
use postretro_level_format::reflection_probes::{
    PROBE_POOL_MARGIN, REFLECTION_DISTANCE_METRES, REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
    REFLECTION_PROBE_NO_TILE, REFLECTION_PROBE_TILE_BORDER, ReflectionProbeClassTiles,
    ReflectionProbeLightShare, ReflectionProbeRecord, ReflectionProbeRelation,
    reflection_probe_full_colour_mip_count, water_probe_slot_bytes, world_probe_slot_bytes,
};

use super::*;

/// A section of `water` water-only and `world` world-only probes at the
/// authored `edge`, its bounds `bounds`, its relation non-empty when
/// `streamed`. Tiles are left empty: the report reads counts and edges.
fn section(
    edge: u32,
    water: usize,
    world: usize,
    bounds: (u32, u32),
    streamed: bool,
) -> ReflectionProbesSection {
    let record = |water_tile: u32, world_tile: u32| ReflectionProbeRecord {
        source_entity: 0,
        box_min: [0.0; 3],
        box_max: [1.0; 3],
        capture_point: [0.5; 3],
        water_tile,
        world_tile,
        lights: [ReflectionProbeLightShare::UNUSED; 4],
    };
    let world_edge = edge >> REFLECTION_PROBE_WORLD_FIRST_MIP;
    let count = water + world;
    ReflectionProbesSection {
        tile_border: REFLECTION_PROBE_TILE_BORDER,
        atlas_format: IRRADIANCE_FORMAT_BC6H,
        distance_format: REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
        water: ReflectionProbeClassTiles {
            tile_dimension: edge,
            colour_mip_count: 1,
            ..ReflectionProbeClassTiles::EMPTY
        },
        world: if world == 0 {
            ReflectionProbeClassTiles::EMPTY
        } else {
            ReflectionProbeClassTiles {
                tile_dimension: world_edge,
                colour_mip_count: reflection_probe_full_colour_mip_count(world_edge),
                ..ReflectionProbeClassTiles::EMPTY
            }
        },
        water_pool_bound: bounds.0,
        world_pool_bound: bounds.1,
        reflection_distance: REFLECTION_DISTANCE_METRES,
        probes: (0..water as u32)
            .map(|i| record(i, REFLECTION_PROBE_NO_TILE))
            .chain((0..world as u32).map(|i| record(REFLECTION_PROBE_NO_TILE, i)))
            .collect(),
        fluid_bindings: Vec::new(),
        world_bindings: Vec::new(),
        relation: if streamed {
            ReflectionProbeRelation {
                offsets: (0..=count as u32).collect(),
                cells: vec![0; count],
            }
        } else {
            ReflectionProbeRelation::default()
        },
    }
}

// AC 10: each class's pool is its bound plus the shared margin, within its
// ceiling and its class's probe count, at the bytes the runtime allocates
// (a world pool's partly used last layer whole); the line names each bound
// and its bytes, at 128 and 512.
#[test]
fn a_streamed_level_reports_each_class_bound_and_the_pool_bytes_the_runtime_allocates() {
    for edge in [128, 512] {
        let report = ProbePoolReport::of(Some(&section(edge, 40, 300, (12, 88), true)));
        let ProbePoolReport::Streamed {
            edge: reported,
            water,
            world,
        } = report.clone()
        else {
            panic!("a non-empty relation streams: {report:?}");
        };
        assert_eq!(reported, edge);
        let water_slots = stream_pool_slots(12, WATER_PROBE_CEILING, 40);
        let world_slots = stream_pool_slots(88, WORLD_PROBE_CEILING, 300);
        assert_eq!(water_slots, PROBE_POOL_MARGIN.of(12) as usize);
        assert_eq!(world_slots, 110);
        assert_eq!(
            water,
            ClassPool {
                probes: 40,
                bound: 12,
                slots: water_slots,
                bytes: water_slots * water_probe_slot_bytes(edge),
            }
        );
        assert_eq!(
            world,
            ClassPool {
                probes: 300,
                bound: 88,
                slots: world_slots,
                // 110 slots take 28 whole 2×2 layers: 112 tiles allocated.
                bytes: 112 * world_probe_slot_bytes(edge),
            }
        );
        let line = report.lines().join("\n");
        for part in [
            format!("at {edge}² tiles"),
            format!("water bound 12 of 40 probe(s), {water_slots} slot(s)"),
            format!("({} B)", water.bytes),
            format!("world-face bound 88 of 300 probe(s), {world_slots} slot(s)"),
            format!("({} B)", world.bytes),
        ] {
            assert!(line.contains(&part), "{edge}: {part}: {line}");
        }
    }
}

// AC 10: a pool never passes its class's probe count, and a level with no
// world-face probes allocates no world pool.
#[test]
fn a_pool_never_passes_its_class_and_no_world_probes_allocate_no_world_pool() {
    let report = ProbePoolReport::of(Some(&section(128, 3, 0, (3, 0), true)));
    let ProbePoolReport::Streamed { water, world, .. } = report else {
        panic!("streams: {report:?}");
    };
    assert_eq!(
        (water.slots, water.bytes),
        (3, 3 * water_probe_slot_bytes(128))
    );
    assert_eq!((world.slots, world.bytes), (0, 0));
}

// AC 4: an empty relation with zero bounds reports every probe resident.
#[test]
fn an_empty_relation_reports_every_probe_resident() {
    let report = ProbePoolReport::of(Some(&section(128, 5, 7, (0, 0), false)));
    let ProbePoolReport::AllResident { water, world, .. } = report.clone() else {
        panic!("all-resident: {report:?}");
    };
    assert_eq!(water.slots, 5);
    assert_eq!(world.slots, 7);
    assert_eq!(
        world.bytes,
        8 * world_probe_slot_bytes(128),
        "two whole layers"
    );
    assert!(report.lines()[0].contains("every probe resident"));
    assert!(ProbePoolReport::of(None).lines().is_empty());
    // The loader's rule: an empty relation beside a bound is not a level
    // without a usable id 51 (the decoder refuses it).
    assert!(matches!(
        ProbePoolReport::of(Some(&section(128, 5, 7, (2, 0), false))),
        ProbePoolReport::Streamed { .. }
    ));
}
