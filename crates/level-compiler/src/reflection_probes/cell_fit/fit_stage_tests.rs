// The per-cell fit through the probe stage on box rooms with hand-built cells and id 51: drops, the stored relation and bounds, the level-cap fallback, pins, tile sizes and warm builds over the fit.
// See: context/lib/resource_management.md §5.3 · build_pipeline.md §Build Cache

use std::sync::Arc;

use log::Level;
use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_format::cells::{CELL_FLAG_DRAWABLE, CellRecord, CellsSection};
use postretro_level_format::cluster_directory::{CanonicalCellPartition, ClusterRecord};
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::reflection_probes::{
    ReflectionProbesSection, WATER_PROBE_CEILING, stream_pool_slots,
};
use postretro_test_log_capture::LogCapture;

use super::super::probe_cache_test_fixtures::{
    ROOM_FACES, ROOM_PITCH, bytes, fresh_cache, one_worker, room_pools, rooms, write_glossy_prm,
};
use super::super::reflection_probes_test_fixtures::{fluid_volume, up_rect, volumes};
use super::super::tests::{LitFloorRoom, with_inputs_at};
use super::super::{
    ClassCeilings, MemoUse, ProbeFitInputs, ProbePoolReport, ProbeTile, ReflectionProbeInputs,
    ReflectionProbeOutcome, bake_or_load_reflection_probes,
};
use super::test_fixtures::residency;
use crate::bake_control::BakeControl;
use crate::cache::StageCache;
use crate::governor::Governor;
use crate::reporter::StageProgress;

/// The cell graph a build fits over.
#[derive(Clone)]
struct Graph {
    id51: Option<CellResidencySetSection>,
    cells: CellsSection,
    partition: CanonicalCellPartition,
    pinned: Vec<u32>,
    distance: f32,
    ceilings: ClassCeilings,
}

/// One open cell over x `x0..x1` of the rooms' height and depth, holding
/// faces `faces`.
fn cell(x0: f32, x1: f32, faces: std::ops::Range<u32>) -> CellRecord {
    CellRecord {
        bounds_min: [x0, 0.0, -3.0],
        bounds_max: [x1, 3.0, 3.0],
        flags: CELL_FLAG_DRAWABLE,
        face_start: faces.start,
        face_count: faces.end - faces.start,
        portal_ref_start: 0,
        portal_ref_count: 0,
    }
}

/// Clusters of `members`, in order.
fn partition(clusters: &[&[u32]]) -> CanonicalCellPartition {
    let mut members = Vec::new();
    let clusters = clusters
        .iter()
        .map(|cluster| {
            let start = members.len() as u32;
            members.extend_from_slice(cluster);
            ClusterRecord {
                bounds_min: [0.0; 3],
                bounds_max: [0.0; 3],
                member_start: start,
                member_count: cluster.len() as u32,
                range_start: 0,
                range_count: 0,
                primitive_count: 0,
                flags: 0,
            }
        })
        .collect();
    CanonicalCellPartition { clusters, members }
}

impl Graph {
    /// One cell per room of [`rooms`], each camera cell reaching
    /// `camera_entries`, every cell its own cluster.
    fn rooms(camera_entries: &[&[(u32, u32)]], ceilings: ClassCeilings) -> Self {
        let count = camera_entries.len() as u32;
        let cells = (0..count)
            .map(|r| {
                let x = ROOM_PITCH * r as f32;
                cell(x - 3.0, x + 3.0, r * ROOM_FACES..(r + 1) * ROOM_FACES)
            })
            .collect();
        let singletons: Vec<[u32; 1]> = (0..count).map(|r| [r]).collect();
        let clusters: Vec<&[u32]> = singletons.iter().map(|c| c.as_slice()).collect();
        Self {
            id51: Some(residency(camera_entries)),
            cells: CellsSection {
                cells,
                portal_refs: Vec::new(),
            },
            partition: partition(&clusters),
            pinned: Vec::new(),
            distance: 24.0,
            ceilings,
        }
    }
}

fn water_ceiling(water: usize) -> ClassCeilings {
    ClassCeilings {
        water,
        ..ClassCeilings::PRODUCTION
    }
}

/// One stage run over `graph` at `tile` under `control`.
fn build_with(
    room: &LitFloorRoom,
    environment: &EnvironmentVolumesSection,
    graph: &Graph,
    tile: ProbeTile,
    cache: Option<&StageCache>,
    control: &BakeControl,
) -> ReflectionProbeOutcome {
    with_inputs_at(room, environment, tile, |inputs| {
        let inputs = ReflectionProbeInputs {
            fit: ProbeFitInputs {
                residency: graph.id51.as_ref(),
                cells: &graph.cells,
                partition: &graph.partition,
                pinned_cell_ids: &graph.pinned,
                reflection_distance: graph.distance,
                ceilings: graph.ceilings,
            },
            ..*inputs
        };
        bake_or_load_reflection_probes(&inputs, cache, control).expect("the stage bakes")
    })
}

fn build(
    room: &LitFloorRoom,
    environment: &EnvironmentVolumesSection,
    graph: &Graph,
    cache: Option<&StageCache>,
) -> ReflectionProbeOutcome {
    build_with(
        room,
        environment,
        graph,
        ProbeTile::DEFAULT,
        cache,
        &BakeControl::unrestricted(),
    )
}

fn section(outcome: &ReflectionProbeOutcome) -> &ReflectionProbesSection {
    outcome.section.as_ref().expect("probes are kept")
}

fn entities(outcome: &ReflectionProbeOutcome) -> Vec<u32> {
    section(outcome)
        .probes
        .iter()
        .map(|p| p.source_entity)
        .collect()
}

/// Room 0 holds a 4 m² pool (entity 20) and a 1 m² pool (entity 21); room 1
/// a 4 m² pool (entity 22). Three derived water probes in record order.
fn three_pools() -> EnvironmentVolumesSection {
    volumes(vec![
        fluid_volume(20, &[up_rect(-2.5, -1.0, -0.5, 1.0, 0.5)]),
        fluid_volume(21, &[up_rect(0.5, -0.5, 1.5, 0.5, 0.5)]),
        fluid_volume(22, &[up_rect(9.0, -1.0, 11.0, 1.0, 0.5)]),
    ])
}

/// Two rooms, each camera cell reaching only its own.
fn two_room_graph(ceilings: ClassCeilings) -> Graph {
    Graph::rooms(&[&[(0, 0)], &[(1, 0)]], ceilings)
}

// AC 1, AC 6, AC 10: room 0's water set holds two probes over a water
// ceiling of one, so its smaller pool drops, with one warning naming the
// count and the worst cell; the level binds only water, so it stores a
// non-empty relation, a water bound of 1 and a world bound of 0. The
// section is byte-identical at one worker and at four.
#[test]
fn an_over_full_cell_drops_its_smaller_water_probe_alike_at_one_and_four_workers() {
    let room = rooms(2);
    let environment = three_pools();
    let graph = two_room_graph(water_ceiling(1));
    let logs = LogCapture::start();
    // Placement warns on the stage's calling thread: this one.
    let four = build_with(
        &room,
        &environment,
        &graph,
        ProbeTile::DEFAULT,
        None,
        &BakeControl::new(
            Arc::new(Governor::new(4, false)),
            &StageProgress::indeterminate(),
        ),
    );
    logs.assert_logged_once(
        Level::Warn,
        "1 derived water probe(s) dropped so every camera cell's water fit set fits the \
         1-probe water ceiling, smallest bound water first; worst camera cell 0 held 2",
    );
    assert_eq!(entities(&four), [20, 22], "the 1 m² pool drops");
    let one = one_worker(|control| {
        build_with(
            &room,
            &environment,
            &graph,
            ProbeTile::DEFAULT,
            None,
            control,
        )
    });
    assert_eq!(bytes(&one), bytes(&four), "one worker equals four");

    let kept = section(&one);
    assert_eq!(kept.relation.cells_of(0), [0]);
    assert_eq!(kept.relation.cells_of(1), [1]);
    assert_eq!((kept.water_pool_bound, kept.world_pool_bound), (1, 0));
    let ProbePoolReport::Streamed { water, world, .. } = ProbePoolReport::of(Some(kept)) else {
        panic!("a usable id 51 streams");
    };
    assert_eq!(water.slots, stream_pool_slots(1, WATER_PROBE_CEILING, 2));
    assert_eq!((world.slots, world.bytes), (0, 0));
}

// AC 2: three probes past a water ceiling of one, but each camera cell
// reaches one: every probe keeps, and no fit warning logs.
#[test]
fn probes_past_the_ceiling_keep_when_each_cell_fits() {
    let room = rooms(3);
    let graph = Graph::rooms(&[&[(0, 0)], &[(1, 0)], &[(2, 0)]], water_ceiling(1));
    let logs = LogCapture::start();
    let outcome = build(&room, &room_pools(&[0, 1, 2]), &graph, None);
    assert_eq!(entities(&outcome), [20, 21, 22]);
    assert!(
        !logs
            .records()
            .iter()
            .any(|r| r.message.contains("fit set fits")),
        "no fit drop"
    );
}

// AC 4: without id 51, or with one unusable for the level's cells, the
// level-wide cap applies as before this brief: nothing drops under a
// lowered ceiling, the relation is empty, the bounds are zero, and the
// bytes equal the build with no fit inputs at all. A lowered cap still
// drops the smallest pool.
#[test]
fn a_level_without_a_usable_id51_keeps_the_level_cap() {
    let room = rooms(2);
    let environment = three_pools();
    let base = with_inputs_at(&room, &environment, ProbeTile::DEFAULT, |inputs| {
        bytes(&bake_or_load_reflection_probes(inputs, None, &BakeControl::unrestricted()).unwrap())
    });
    let mut graph = two_room_graph(water_ceiling(1));
    graph.id51 = None;
    let absent = build(&room, &environment, &graph, None);
    graph.id51 = Some(residency(&[&[(0, 0)]]));
    let unusable = build(&room, &environment, &graph, None);
    for outcome in [&absent, &unusable] {
        assert_eq!(entities(outcome), [20, 21, 22], "nothing drops");
        let kept = section(outcome);
        assert!(kept.relation.is_empty());
        assert_eq!((kept.water_pool_bound, kept.world_pool_bound), (0, 0));
        assert_eq!(bytes(outcome), base, "byte-identical to the level cap");
    }
    let capped = with_inputs_at(&room, &environment, ProbeTile::DEFAULT, |inputs| {
        let inputs = ReflectionProbeInputs {
            probe_cap: 2,
            ..*inputs
        };
        bake_or_load_reflection_probes(&inputs, None, &BakeControl::unrestricted()).unwrap()
    });
    assert_eq!(
        entities(&capped),
        [20, 22],
        "the cap keeps the larger pools"
    );
}

/// Room 0 split at x = `boundary` into cell 0 (holding its faces) and cell
/// 1; each camera cell reaches both.
fn split_room(boundary: f32) -> Graph {
    let mut graph = Graph::rooms(
        &[&[(0, 0), (1, 4)], &[(1, 0), (0, 4)]],
        ClassCeilings::PRODUCTION,
    );
    graph.cells.cells = vec![
        cell(-3.0, boundary, 0..ROOM_FACES),
        cell(boundary, 3.0, ROOM_FACES..ROOM_FACES),
    ];
    graph
}

// AC 7: a pool across a cell boundary lists both cells; moving the
// boundary past it moves the relation, and that change alone re-captures
// no probe: placement re-runs, every entry serves, and the build equals
// cold.
#[test]
fn the_relation_follows_cell_boundaries_and_recaptures_nothing() {
    let room = rooms(1);
    let environment = room_pools(&[0]);
    let (_dir, cache) = fresh_cache();
    let across = build(&room, &environment, &split_room(0.0), Some(&cache));
    assert_eq!(section(&across).relation.cells_of(0), [0, 1]);
    assert_eq!(across.served, [false]);

    let moved_graph = split_room(-2.0);
    let moved = build(&room, &environment, &moved_graph, Some(&cache));
    assert_eq!(
        section(&moved).relation.cells_of(0),
        [1],
        "the pool left cell 0"
    );
    assert_eq!(moved.placement, MemoUse::Miss, "a cell change refits");
    assert_eq!(
        moved.served,
        [true],
        "the relation alone re-captures nothing"
    );
    assert_eq!(
        bytes(&moved),
        bytes(&build(&room, &environment, &moved_graph, None))
    );
}

// AC 7: a probe whose faces touch no runtime cell is never demanded, so it
// drops, warning; every kept probe lists a cell.
#[test]
fn a_probe_in_no_cell_drops_and_every_kept_probe_lists_a_cell() {
    let room = rooms(2);
    // One cell, over room 0 alone.
    let graph = Graph::rooms(&[&[(0, 0)]], ClassCeilings::PRODUCTION);
    let logs = LogCapture::start();
    let outcome = build(&room, &room_pools(&[0, 1]), &graph, None);
    logs.assert_logged_once(
        Level::Warn,
        "1 probe(s) bind faces in no runtime cell, so no camera cell demands them",
    );
    assert_eq!(entities(&outcome), [20]);
    let kept = section(&outcome);
    assert!((0..kept.probes.len()).all(|p| !kept.relation.cells_of(p).is_empty()));
}

// AC 8, AC 9, AC 10: pinning cell 1, one cell of the cluster {1, 2}, pins
// both, so every camera cell's water set holds rooms 1's and 2's probes and
// the bound is room 0's three, not two. The pin alone refits placement,
// re-captures nothing and equals cold.
#[test]
fn a_pin_on_one_cell_pins_its_whole_cluster_and_builds_warm_equal_to_cold() {
    let room = rooms(3);
    let environment = room_pools(&[0, 1, 2]);
    let mut graph = Graph::rooms(
        &[&[(0, 0)], &[(1, 0)], &[(2, 0)]],
        ClassCeilings::PRODUCTION,
    );
    graph.partition = partition(&[&[0], &[1, 2]]);
    let (_dir, cache) = fresh_cache();
    let unpinned = build(&room, &environment, &graph, Some(&cache));
    assert_eq!(section(&unpinned).water_pool_bound, 1);

    graph.pinned = vec![1];
    let pinned = build(&room, &environment, &graph, Some(&cache));
    assert_eq!(pinned.placement, MemoUse::Miss, "a pin change refits");
    assert_eq!(pinned.served, [true, true, true]);
    assert_eq!(
        section(&pinned).water_pool_bound,
        3,
        "camera 0 holds its own probe and the whole pinned cluster's"
    );
    assert_eq!(
        bytes(&pinned),
        bytes(&build(&room, &environment, &graph, None))
    );
}

// AC 11: the authored tile never changes which probes a level keeps or
// its bounds.
#[test]
fn tile_size_changes_neither_kept_probes_nor_bounds() {
    let room = rooms(2);
    let environment = three_pools();
    let graph = two_room_graph(water_ceiling(1));
    let at = |tile| {
        let outcome = build_with(
            &room,
            &environment,
            &graph,
            tile,
            None,
            &BakeControl::unrestricted(),
        );
        let kept = section(&outcome);
        (
            entities(&outcome),
            kept.water_pool_bound,
            kept.world_pool_bound,
            kept.relation.clone(),
        )
    };
    let small = at(ProbeTile::authored(128).unwrap());
    let large = at(ProbeTile::authored(512).unwrap());
    assert_eq!(small, large);
    assert_eq!(small.0, [20, 22]);
}

// AC 12: over one cache, raising the water ceiling keeps the pool a lower
// ceiling dropped and captures only it; a no-op build after serves every
// probe from cache. Each equals cold.
#[test]
fn a_ceiling_change_captures_only_newly_kept_probes() {
    let room = rooms(2);
    let environment = three_pools();
    let (_dir, cache) = fresh_cache();
    let step = |graph: &Graph| {
        let warm = build(&room, &environment, graph, Some(&cache));
        assert_eq!(
            bytes(&warm),
            bytes(&build(&room, &environment, graph, None))
        );
        warm
    };
    let lowered = step(&two_room_graph(water_ceiling(1)));
    assert_eq!(lowered.served, [false, false]);
    let raised = step(&two_room_graph(ClassCeilings::PRODUCTION));
    assert_eq!(entities(&raised), [20, 21, 22]);
    assert_eq!(raised.placement, MemoUse::Miss);
    assert_eq!(
        raised.served,
        [true, false, true],
        "only the newly kept pool captures"
    );
    let again = step(&two_room_graph(ClassCeilings::PRODUCTION));
    assert_eq!(again.placement, MemoUse::Hit);
    assert_eq!(
        again.served,
        [true, true, true],
        "a no-op serves every probe"
    );
}

/// Three rooms, glossy floors in rooms 1 and 2: two derived world probes of
/// equal area, 4 m and 14 m past room 0's bounds.
fn glossy_floors() -> LitFloorRoom {
    let mut room = rooms(3);
    room.extras.glossy_reflections = true;
    write_glossy_prm(room.prm_dir.path(), [99; 32]);
    for r in [1, 2] {
        room.keys.insert(format!("floor{r}"), [99; 32]);
    }
    room
}

// AC 3, AC 6, AC 12: camera 0 reaches every room, under a world ceiling of
// one. At 24 m both glossy floors are within the reflection distance, so the
// later drops; at 10 m only room 1's is, and both keep, the change capturing
// only room 2's probe. The header carries the distance the fit used, and a
// world-only level stores a zero water bound. Each equals cold.
#[test]
fn a_reflection_distance_change_captures_only_newly_kept_world_probes() {
    let room = glossy_floors();
    let environment = volumes(Vec::new());
    let mut graph = Graph::rooms(
        &[&[(0, 0), (1, 8), (2, 16)], &[(1, 0)], &[(2, 0)]],
        ClassCeilings {
            world: 1,
            ..ClassCeilings::PRODUCTION
        },
    );
    let (_dir, cache) = fresh_cache();
    let step = |graph: &Graph| {
        let warm = build(&room, &environment, graph, Some(&cache));
        assert_eq!(
            bytes(&warm),
            bytes(&build(&room, &environment, graph, None))
        );
        warm
    };
    let far = step(&graph);
    let world_faces = |outcome: &ReflectionProbeOutcome| {
        section(outcome)
            .world_bindings
            .iter()
            .map(|binding| binding.face)
            .collect::<Vec<_>>()
    };
    assert_eq!(world_faces(&far), [ROOM_FACES], "room 2's floor drops");
    assert_eq!(far.served, [false]);

    graph.distance = 10.0;
    let near = step(&graph);
    assert_eq!(world_faces(&near), [ROOM_FACES, 2 * ROOM_FACES]);
    assert_eq!(near.served, [true, false], "only room 2's probe captures");
    let kept = section(&near);
    assert_eq!(kept.reflection_distance, 10.0);
    assert_eq!((kept.water_pool_bound, kept.world_pool_bound), (0, 1));
    assert!(!kept.relation.is_empty());
}
