// The leak test on synthetic trees and on the committed leak fixtures.
// See: context/lib/testing_guide.md

use std::path::PathBuf;

use glam::DVec3;
use postretro_test_log_capture::LogCapture;

use super::*;
use crate::format::quake_map::{engine_to_map_units, map_units_to_engine};
use crate::map_data::MapData;
use crate::map_format::MapFormat;
use crate::partition::{BspLeaf, BspNode};
use crate::pipeline::runtime_cells;
use crate::visibility::void_reach;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/leaks/{name}.map"))
}

/// Parse and partition a fixture, then test its entity seeds and `from`
/// points, given in map units.
fn check_fixture(name: &str, from: &[[f64; 3]]) -> (MapData, LeakCheck) {
    let map = crate::parse::parse_map_file(&fixture(name), MapFormat::IdTech2).expect("parses");
    let partition = runtime_cells::partition_with_occluders(
        &map.brush_volumes,
        &vec![false; map.brush_volumes.len()],
        &map.kinematic_movers,
        &map.seams,
        runtime_cells::quake_pitch_m(),
    )
    .expect("partitions");
    let check = check(
        &partition.result.tree,
        &partition.void_reach,
        &map.brush_volumes,
        &vec![false; map.brush_volumes.len()],
        map.leak_seeds.iter().map(|seed| seed.point).chain(
            from.iter()
                .map(|&point| map_units_to_engine(DVec3::from(point), MapFormat::IdTech2)),
        ),
    );
    (map, check)
}

/// The brush namer of a map with no see-through brush.
fn no_brush(brush: usize) -> String {
    panic!("no way out crosses a see-through brush, yet brush {brush} is named")
}

fn units(point: DVec3) -> DVec3 {
    engine_to_map_units(point, MapFormat::IdTech2)
}

fn path_in_units(outcome: &SeedOutcome) -> Vec<DVec3> {
    match outcome {
        SeedOutcome::Leaks { path, .. } => path.iter().map(|&point| units(point)).collect(),
        other => panic!("expected a leak, got {other:?}"),
    }
}

/// The fixtures' room spans 0..256 on x and y and 0..128 on z inside walls
/// 16 units thick.
const ROOM_BOUNDS: ([f64; 3], [f64; 3]) = ([-16.0, -16.0, -16.0], [272.0, 272.0, 144.0]);

fn within_room_bounds(point: DVec3) -> bool {
    let (min, max) = ROOM_BOUNDS;
    (0..3).all(|axis| point[axis] >= min[axis] - 0.05 && point[axis] <= max[axis] + 0.05)
}

#[test]
fn sealed_room_light_is_sealed() {
    let (map, check) = check_fixture("sealed", &[]);
    assert!(!check.probe_in_solid);
    assert_eq!(
        map.leak_seeds.len(),
        1,
        "the light seeds; the region does not"
    );
    assert_eq!(check.outcomes, vec![SeedOutcome::Sealed]);
}

#[test]
fn opened_room_light_leaks_through_the_opening_and_the_path_stays_in_the_bounds() {
    let (_, check) = check_fixture("opened", &[]);
    let path = path_in_units(&check.outcomes[0]);
    assert!(!path.is_empty());
    assert!(
        path.iter().all(|&point| within_room_bounds(point)),
        "every path point lies within the brush bounds: {path:?}"
    );
    // The opening is cut through the outermost wall, x 256..272, y 96..160,
    // z 32..96: its outer face lies on the brush bounds' +x face and is
    // kept (R5).
    let outer = DVec3::new(272.0, 128.0, 64.0);
    assert!(
        path.iter().any(|point| point.distance(outer) < 1e-6),
        "the path holds the opening's centre on the bounds face: {path:?}"
    );
}

// R1: the spawn's canonical point is its feet, on the floor plane.
#[test]
fn player_spawn_on_the_floor_of_a_leaking_room_leaks() {
    let (map, check) = check_fixture("spawn", &[]);
    assert_eq!(map.leak_seeds.len(), 1);
    assert_eq!(map.leak_seeds[0].classname, "player_spawn");
    assert!(units(map.leak_seeds[0].point).distance(DVec3::new(64.0, 64.0, 0.0)) < 1e-9);
    assert!(units(map.leak_seeds[0].authored).distance(DVec3::new(64.0, 64.0, 24.0)) < 1e-9);
    assert!(check.outcomes[0].leaks(), "{:?}", check.outcomes);
}

#[test]
fn light_flush_on_a_wall_of_a_leaking_room_leaks_rather_than_reading_as_solid() {
    let (_, check) = check_fixture("flush", &[]);
    assert!(
        matches!(check.outcomes[0], SeedOutcome::Leaks { .. }),
        "{:?}",
        check.outcomes
    );
}

#[test]
fn map_note_seeds_nothing_and_a_light_past_the_brushes_lies_outside() {
    let (map, check) = check_fixture("note-outside", &[]);
    let classes: Vec<&str> = map
        .leak_seeds
        .iter()
        .map(|seed| seed.classname.as_str())
        .collect();
    assert_eq!(classes, ["light"]);
    assert_eq!(check.outcomes, vec![SeedOutcome::Outside]);
}

#[test]
fn from_points_find_a_room_no_entity_reaches() {
    let inside_annex = [128.0, 640.0, 64.0];
    let in_a_wall = [-8.0, 128.0, 64.0];
    let (_, check) = check_fixture("annex", &[inside_annex, in_a_wall]);
    assert_eq!(check.outcomes[0], SeedOutcome::Sealed, "the hall's light");
    assert!(
        matches!(check.outcomes[1], SeedOutcome::Leaks { .. }),
        "{:?}",
        check.outcomes
    );
    assert_eq!(check.outcomes[2], SeedOutcome::Solid);

    let (_, sealed) = check_fixture("annex-sealed", &[inside_annex]);
    assert_eq!(
        sealed.outcomes,
        vec![SeedOutcome::Sealed, SeedOutcome::Sealed]
    );
}

#[test]
fn two_runs_report_identical_paths() {
    let (_, first) = check_fixture("twins", &[[200.0, 200.0, 64.0]]);
    let (_, second) = check_fixture("twins", &[[200.0, 200.0, 64.0]]);
    assert_eq!(first, second);
    assert_eq!(first.outcomes.len(), 4);
    assert!(first.outcomes.iter().all(SeedOutcome::leaks));
}

#[test]
fn build_warns_once_per_leaking_entity_by_its_authored_origin() {
    let (spawn, spawn_check) = check_fixture("spawn", &[]);
    let (sealed, sealed_check) = check_fixture("sealed", &[]);
    let capture = LogCapture::start();
    warn_leaks(&spawn_check, &spawn.leak_seeds, &no_brush);
    capture.assert_logged_once(
        log::Level::Warn,
        "Leak: entity 1 'player_spawn' at origin \"64 64 24\" is reachable from outside",
    );
    capture.clear();
    warn_leaks(&sealed_check, &sealed.leak_seeds, &no_brush);
    capture.assert_not_logged(log::Level::Warn, "Leak:");
}

#[test]
fn fail_on_leak_fails_a_leak_and_passes_a_sealed_map() {
    let (map, check) = check_fixture("opened", &[]);
    let error = fail_on_leak(&check, &map.leak_seeds, &no_brush).expect_err("a leak fails");
    assert!(
        error
            .to_string()
            .contains("entity 2 'light' at origin \"128 128 64\""),
        "{error}"
    );
    let (map, check) = check_fixture("sealed", &[]);
    fail_on_leak(&check, &map.leak_seeds, &no_brush).expect("a sealed map passes");
}

/// One plane on x = 0: leaf 0 behind it, leaf 1 in front. The probe lands
/// past the leaves' bounds in front, in leaf 1.
fn two_leaf_tree(front_solid: bool) -> BspTree {
    let leaf = |min: DVec3, max: DVec3, is_solid| BspLeaf {
        face_indices: Vec::new(),
        bounds: Aabb { min, max },
        is_solid,
        defining_planes: Vec::new(),
    };
    BspTree {
        nodes: vec![BspNode {
            plane_normal: DVec3::X,
            plane_distance: 0.0,
            front: BspChild::Leaf(1),
            back: BspChild::Leaf(0),
            parent: None,
        }],
        leaves: vec![
            leaf(
                DVec3::new(-10.0, 0.0, 0.0),
                DVec3::new(0.0, 10.0, 10.0),
                false,
            ),
            leaf(DVec3::ZERO, DVec3::splat(10.0), front_solid),
        ],
    }
}

// The probe cannot land in solid on an ordinary map (the world box carries
// slack past every brush), so the refusal is proved on a synthetic tree.
#[test]
fn probe_in_solid_tests_no_seed_and_fails_the_gate_naming_why() {
    let tree = two_leaf_tree(true);
    let reach = void_reach(&tree, &[]);
    let check = check(&tree, &reach, &[], &[], [DVec3::new(-5.0, 5.0, 5.0)]);
    assert!(check.probe_in_solid);
    assert!(check.outcomes.is_empty());

    let capture = LogCapture::start();
    warn_leaks(&check, &[], &no_brush);
    capture.assert_not_logged(log::Level::Warn, "Leak:");

    let error = fail_on_leak(&check, &[], &no_brush).expect_err("a gate that cannot tell fails");
    assert!(
        error.to_string().contains("outside probe landed in solid"),
        "{error}"
    );
}

#[test]
fn void_reach_walks_back_through_each_portal_to_the_probe() {
    let tree = two_leaf_tree(false);
    let portal = crate::portals::Portal {
        polygon: vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(0.0, 4.0, 0.0),
            DVec3::new(0.0, 4.0, 2.0),
            DVec3::new(0.0, 2.0, 2.0),
            DVec3::new(0.0, 0.0, 2.0),
        ],
        front_leaf: 1,
        back_leaf: 0,
    };
    let reach = void_reach(&tree, &[portal]);
    assert_eq!(reach.depth(1), Some(0), "the probe leaf");
    assert_eq!(reach.depth(0), Some(1));
    // The vertex on the top edge does not pull the centre off the
    // rectangle's middle.
    let path = reach.path_out(0);
    assert_eq!(path.len(), 1);
    assert!(
        path[0].distance(DVec3::new(0.0, 2.0, 1.0)) < 1e-12,
        "{path:?}"
    );
    assert!(reach.path_out(1).is_empty());
}
