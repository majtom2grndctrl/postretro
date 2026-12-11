//! Load-time tables from a decoded section, the residency mode choice, and
//! the probe read permits.

use std::collections::BTreeSet;

use postretro_level_format::cell_residency_set::{CellResidencySetSection, ResidencyEntry};
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1, REFLECTION_PROBE_NO_TILE,
    REFLECTION_PROBE_TILE_BORDER, ReflectionProbeClassTiles, ReflectionProbeLightShare,
    ReflectionProbeRecord, ReflectionProbeRelation, ReflectionProbeWorldBinding,
    ReflectionProbesSection, WATER_PROBE_CEILING,
};
use postretro_level_loader::{
    ReflectionProbeResidency, ReflectionProbeStreamingMode, select_reflection_probe_residency,
};

use super::tables::ProbeLevelTables;
use super::test_fixtures::*;
use super::{
    MAX_OPTIONAL_PROBE_STREAM_PERMITS, MAX_PROBE_STREAM_PERMITS, ProbeStreamingError,
    probe_permit_limit,
};
use crate::streaming::cluster_hints::ClusterHints;
use crate::streaming::drain_budget::DrainClass;

fn record(water_tile: u32, world_tile: u32) -> ReflectionProbeRecord {
    ReflectionProbeRecord {
        source_entity: 0,
        box_min: [0.0; 3],
        box_max: [1.0; 3],
        capture_point: [0.5; 3],
        water_tile,
        world_tile,
        lights: [ReflectionProbeLightShare::UNUSED; 4],
    }
}

/// A records-only section: `(water, world)` membership per probe.
fn section(
    classes: &[(bool, bool)],
    relation: ReflectionProbeRelation,
    bounds: (u32, u32),
) -> ReflectionProbesSection {
    let mut water = 0;
    let mut world = 0;
    let next = |member: bool, count: &mut u32| {
        if member {
            *count += 1;
            *count - 1
        } else {
            REFLECTION_PROBE_NO_TILE
        }
    };
    let probes = classes
        .iter()
        .map(|&(w, g)| {
            let water_tile = next(w, &mut water);
            record(water_tile, next(g, &mut world))
        })
        .collect();
    ReflectionProbesSection {
        tile_border: REFLECTION_PROBE_TILE_BORDER,
        atlas_format: IRRADIANCE_FORMAT_BC6H,
        distance_format: REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
        // Records only: each class's layout, no tile byte.
        water: layout(8, 1),
        world: layout(8, 2),
        water_pool_bound: bounds.0,
        world_pool_bound: bounds.1,
        reflection_distance: 24.0,
        probes,
        fluid_bindings: Vec::new(),
        world_bindings: Vec::new(),
        relation,
    }
}

fn layout(tile_dimension: u32, colour_mip_count: u32) -> ReflectionProbeClassTiles {
    ReflectionProbeClassTiles {
        tile_dimension,
        colour_mip_count,
        ..ReflectionProbeClassTiles::EMPTY
    }
}

fn usable_set(cells: u32) -> CellResidencySetSection {
    CellResidencySetSection {
        max_lead: 0,
        offsets: (0..=cells).collect(),
        entries: (0..cells)
            .map(|cell_id| ResidencyEntry { lead: 0, cell_id })
            .collect(),
    }
}

// The tables read class membership from each record's tiles, group world
// face boxes by probe, widen id-49 pins to their clusters' cells, and take
// each cell's cluster priority.
#[test]
fn tables_from_a_section_read_membership_faces_pins_and_priorities() {
    let mut section = section(
        &[(true, false), (false, true), (true, true)],
        ReflectionProbeRelation {
            offsets: vec![0, 1, 3, 4],
            cells: vec![0, 1, 3, 3],
        },
        (2, 2),
    );
    section.world_bindings = vec![
        ReflectionProbeWorldBinding { face: 7, probe: 1 },
        ReflectionProbeWorldBinding { face: 9, probe: 2 },
        ReflectionProbeWorldBinding { face: 11, probe: 1 },
    ];
    // Binding order interleaves probes: probe 1 gets the far cell-8 face and
    // the near cell-1 face, probe 2 the far cell-9 face.
    let faces = [face_in(8), face_in(9), face_in(1)];
    let hints = ClusterHints {
        cell_to_cluster: vec![0, 0, 1, 1],
        pinned: BTreeSet::from([1]),
        priority: vec![2, 3],
    };
    let tables = ProbeLevelTables::from_section(
        &section,
        &faces,
        (0..4).map(cell_box).collect(),
        Some(&hints),
    )
    .unwrap();
    assert!(tables.in_class(0, WATER) && !tables.in_class(0, WORLD));
    assert!(!tables.in_class(1, WATER) && tables.in_class(1, WORLD));
    assert!(tables.in_class(2, WATER) && tables.in_class(2, WORLD));
    assert_eq!(tables.pinned_cells(), [2, 3]);
    assert_eq!((tables.cell_priority(1), tables.cell_priority(2)), (2, 3));
    assert_eq!(tables.probes_in(3), [1, 2]);
    // Any one bound face within 24 m reflects: probe 1's cell-1 face does;
    // probe 2's only face is 81 m off.
    assert!(tables.reflects_from(1, 0));
    assert!(!tables.reflects_from(2, 0));
    // Pools at the bound plus the shared margin, within each class's count.
    assert_eq!((tables.slots(WATER), tables.slots(WORLD)), (2, 2));
    assert!(tables.heap_bytes() > 0);
}

// Regression: a class whose tile layout its pool cannot hold got slots
// from its bound alone, so the controller planned installs the renderer's
// empty pool refused whole, rolling back both classes until the level
// declined. Its probes now load out of the class: the other class streams.
#[test]
fn a_class_whose_layout_cannot_be_pooled_loads_empty_and_the_other_streams() {
    let mut section = section(
        &[(true, false), (true, true), (false, true)],
        ReflectionProbeRelation {
            offsets: vec![0, 1, 2, 3],
            cells: vec![0, 0, 0],
        },
        (2, 2),
    );
    section.world_bindings = vec![
        ReflectionProbeWorldBinding { face: 3, probe: 1 },
        ReflectionProbeWorldBinding { face: 4, probe: 2 },
    ];
    // A world edge off whole 4×4 blocks fails the renderer's layout gate.
    section.world = layout(6, 1);
    let tables = ProbeLevelTables::from_section(
        &section,
        &[face_in(0), face_in(0)],
        (0..2).map(cell_box).collect(),
        None,
    )
    .unwrap();
    assert_eq!((tables.slots(WATER), tables.slots(WORLD)), (2, 0));
    assert_eq!(tables.class_count(WORLD), 0);
    let mut controller = super::controller::ProbeResidencyController::new(tables);
    let set = usable_set(2);
    let mut pools = Pools::new(&controller, 3);
    step(&mut controller, &set, &view(0, &[0]), 0.0);
    assert_eq!(controller.wanted(WATER).collect::<Vec<_>>(), [0, 1]);
    assert_eq!(controller.wanted(WORLD).count(), 0);
    assert!(controller.refused(WORLD).is_empty());
    pools.fill(&mut controller);
    assert!(controller.is_resident(WATER, 0) && controller.is_resident(WATER, 1));
    let world = pools.drain(&mut controller, WORLD, &[1, 2]);
    assert!(world.install.is_empty(), "{world:?}");
    assert_eq!(controller.unsettled(), Some(0));
}

#[test]
fn tables_refuse_inputs_that_disagree() {
    let section = section(
        &[(true, false)],
        ReflectionProbeRelation {
            offsets: vec![0, 1],
            cells: vec![5],
        },
        (1, 0),
    );
    let error = ProbeLevelTables::from_section(&section, &[], (0..2).map(cell_box).collect(), None)
        .unwrap_err();
    assert!(matches!(error, ProbeStreamingError::Level(_)), "{error}");
    let error = ProbeLevelTables::from_section(
        &section,
        &[face_in(0)],
        (0..6).map(cell_box).collect(),
        None,
    )
    .unwrap_err();
    assert!(error.to_string().contains("world face boxes"), "{error}");
}

// A level without a usable id 51 (empty relation and zero bounds, or no id
// 51 for its cells) loads all-resident in either mode; otherwise `stream`
// streams, and `all-resident` loads all-resident unless a class passes its
// ceiling, which streams and names the count.
#[test]
fn probe_residency_choice_follows_mode_id51_and_ceilings() {
    use ReflectionProbeStreamingMode::{AllResident, Stream};
    let set = usable_set(2);
    let streamable = section(
        &[(true, false), (false, true)],
        ReflectionProbeRelation {
            offsets: vec![0, 1, 2],
            cells: vec![0, 1],
        },
        (1, 1),
    );
    let not_streamable = section(&[(true, false)], ReflectionProbeRelation::default(), (0, 0));
    // The session passes `set.is_usable(cell_count)` as the usable flag.
    let choose =
        |mode, section: &ReflectionProbesSection, set: Option<&CellResidencySetSection>, cells| {
            let usable = set.is_some_and(|set| set.is_usable(cells));
            select_reflection_probe_residency(mode, section, usable)
        };
    let stream = ReflectionProbeResidency::Stream {
        past_ceiling: [0, 0],
    };
    assert_eq!(choose(Stream, &streamable, Some(&set), 2), stream);
    assert_eq!(
        choose(AllResident, &streamable, Some(&set), 2),
        ReflectionProbeResidency::AllResident
    );
    for mode in [Stream, AllResident] {
        assert_eq!(
            choose(mode, &not_streamable, Some(&set), 2),
            ReflectionProbeResidency::AllResident
        );
        assert_eq!(
            choose(mode, &streamable, None, 2),
            ReflectionProbeResidency::AllResident
        );
        assert_eq!(
            choose(mode, &streamable, Some(&set), 3),
            ReflectionProbeResidency::AllResident,
            "id 51 for another cell count"
        );
    }
    let count = WATER_PROBE_CEILING + 1;
    let past = section(
        &vec![(true, false); count],
        ReflectionProbeRelation {
            offsets: (0..=count as u32).collect(),
            cells: vec![0; count],
        },
        (8, 0),
    );
    assert_eq!(
        choose(AllResident, &past, Some(&set), 2),
        ReflectionProbeResidency::Stream {
            past_ceiling: [count, 0]
        }
    );
}

// Band reads take at most half the probe permits, as SH's band.
#[test]
fn band_reads_take_at_most_half_the_probe_permits() {
    assert_eq!(
        probe_permit_limit(DrainClass::Visible),
        MAX_PROBE_STREAM_PERMITS
    );
    assert_eq!(
        probe_permit_limit(DrainClass::Lead),
        MAX_PROBE_STREAM_PERMITS
    );
    assert_eq!(
        probe_permit_limit(DrainClass::Prefetch),
        MAX_OPTIONAL_PROBE_STREAM_PERMITS
    );
    assert_eq!(
        MAX_OPTIONAL_PROBE_STREAM_PERMITS * 2,
        MAX_PROBE_STREAM_PERMITS
    );
}
