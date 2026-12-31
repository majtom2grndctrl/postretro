use std::path::Path;

use log::Level;
use postretro_level_format::environment_volumes::EnvironmentPlane;
use postretro_level_format::texture_names::TextureNamesSection;
use postretro_test_log_capture::LogCapture;

use super::*;
use crate::map_data::MapData;
use crate::pipeline::runtime_cells::ShippedCells;
use crate::pipeline::runtime_cells::test_fixtures::MapText;
use crate::seam_windows::{SeamWindowInputs, plan_seam_windows};
use crate::{pack, visibility};

type Box3 = ([f64; 3], [f64; 3]);

/// The doorways between the airlock hall's three rooms, which run along X at
/// 0–256, 272–752 and 768–1024. Map units.
const WEST_DOOR: Box3 = ([256.0, 96.0, 0.0], [272.0, 160.0, 112.0]);
const EAST_DOOR: Box3 = ([752.0, 96.0, 0.0], [768.0, 160.0, 112.0]);
/// The middle room.
const MIDDLE: Box3 = ([272.0, 0.0, 0.0], [752.0, 256.0, 128.0]);

/// Three rooms in a row, each open to the next through one doorway.
fn airlock() -> MapText {
    let mut map = MapText::new();
    map.hall([1024.0, 256.0, 128.0]);
    for (min, max) in [WEST_DOOR, EAST_DOOR] {
        map.solid([min[0], 0.0, 0.0], [max[0], min[1], 128.0])
            .solid([min[0], max[1], 0.0], [max[0], 256.0, 128.0])
            .solid([min[0], min[1], max[2]], [max[0], max[1], 128.0]);
    }
    map
}

fn seam(map: &mut MapText, mode: &str, brushes: &[Box3]) {
    map.brush_entity(
        "level_seam",
        &[("name", "lock"), ("target", "next"), ("mode", mode)],
        brushes,
    );
}

/// A door that moves from the level's start.
fn moving_door(map: &mut MapText, name: &str, door: Box3) {
    let (first, second) = (format!("{name}_a"), format!("{name}_b"));
    waypoint(map, &first, Some(&second), door, 0.0);
    waypoint(map, &second, None, door, 100.0);
    mover(map, name, &first, &[("start_on_spawn", "1")], door);
}

/// A mover that fills `door` and only turns in place.
fn turning_door(map: &mut MapText, name: &str, door: Box3) {
    let only = format!("{name}_a");
    waypoint(map, &only, None, door, 0.0);
    let turns = [("spin_axis", "0 0 1"), ("spin_speed", "45")];
    mover(map, name, &only, &turns, door);
}

fn mover(map: &mut MapText, name: &str, path: &str, extra: &[(&str, &str)], door: Box3) {
    let mut keys = vec![
        ("name", name),
        ("path", path),
        ("speed", "4"),
        ("move_mode", "once"),
    ];
    keys.extend_from_slice(extra);
    map.brush_entity("kinematic_mover", &keys, &[door]);
}

fn waypoint(map: &mut MapText, name: &str, next: Option<&str>, (min, max): Box3, rise: f64) {
    let [x, y, z] = [0, 1, 2].map(|axis| (min[axis] + max[axis]) / 2.0);
    let origin = format!("{x} {y} {}", z + rise);
    let mut keys = vec![("name", name), ("origin", origin.as_str())];
    keys.extend(next.map(|next| ("next", next)));
    map.point_entity("kinematic_waypoint", &keys);
}

fn warnings(map_data: &MapData) -> Vec<String> {
    with_inputs(map_data, |inputs| {
        check(inputs)
            .unwrap()
            .iter()
            .map(|(seam, fault)| warning(*seam, fault, inputs, MapFormat::IdTech2))
            .collect()
    })
}

/// `read` over the sections the pipeline would check `map_data` by.
fn with_inputs<T>(map_data: &MapData, read: impl FnOnce(&SeamSightInputs<'_>) -> T) -> T {
    let pitch_m = crate::partition::resolve_cell_pitch(map_data.cell_grid_pitch_m).unwrap();
    let shipped = ShippedCells::of_map(map_data, pitch_m).expect("the map partitions");
    let runtime = &shipped.runtime;
    let exterior = &runtime.cells.exterior_cells;
    let vis = visibility::encode_vis(&runtime.cells.tree, exterior);
    let portals = pack::encode_portals(&runtime.portals).unwrap();
    let cells = pack::encode_cells(&vis.leaves_section, &portals, exterior).unwrap();
    let movers = crate::kinematic_geometry::encode_kinematic_geometry_section(
        &map_data.kinematic_movers,
        &Default::default(),
        &[],
        &runtime.portals,
        &mut TextureNamesSection { names: Vec::new() },
    );
    let windows = plan_seam_windows(SeamWindowInputs {
        seams: &map_data.seams,
        authored: &map_data.seam_prefetch_regions,
        cells: &cells,
        portals: &portals,
        hulls: &runtime.cells.hulls,
    })
    .unwrap();
    read(&SeamSightInputs {
        seams: &map_data.seams,
        windows: &windows,
        cells: &cells,
        portals: &portals,
        tree: &runtime.cells.tree,
        movers: movers.as_ref(),
    })
}

#[test]
fn a_seam_between_two_closed_doors_draws_no_warning() {
    let mut map = airlock();
    map.mover("west", &[WEST_DOOR], 100.0)
        .mover("east", &[EAST_DOOR], 100.0);
    seam(&mut map, "seamless", &[MIDDLE]);
    assert_eq!(warnings(&map.parse()), Vec::<String>::new());
}

#[test]
fn a_seam_with_a_doorway_no_door_closes_says_where_it_sees_out() {
    let mut map = airlock();
    map.mover("west", &[WEST_DOOR], 100.0);
    seam(&mut map, "seamless", &[MIDDLE]);
    let warnings = warnings(&map.parse());
    let [warning] = warnings.as_slice() else {
        panic!("one warning: {warnings:?}");
    };
    assert!(warning.contains("Seam `lock` can never cross"), "{warning}");
    // The open doorway's near face, and not the closed one's.
    assert!(warning.contains("near (752, 128, 56)."), "{warning}");
    assert!(!warning.contains("272"), "{warning}");
}

#[test]
fn a_closed_door_beside_an_open_doorway_to_the_same_room_is_no_opening() {
    let doorway = PortalRecord {
        vertex_start: 0,
        vertex_count: 0,
        front_leaf: 0,
        back_leaf: 1,
    };
    let two = PortalsSection {
        vertices: Vec::new(),
        portals: vec![doorway.clone(), doorway],
    };
    assert_eq!(openings_out(&two, &[0], &[0, 1], &[false; 2]), [0, 1]);
    assert_eq!(openings_out(&two, &[0], &[0, 1], &[true, false]), [1]);
}

#[test]
fn a_warning_lists_the_first_openings_and_counts_the_rest() {
    let mut map = airlock();
    seam(&mut map, "seamless", &[MIDDLE]);
    let map = map.parse();
    let text = |openings: usize| {
        let fault = SeamSightFault::NeverBlind {
            eyes: 1,
            best_eye: Vec3::ZERO,
            openings: vec![0; openings],
        };
        with_inputs(&map, |inputs| {
            warning(0, &fault, inputs, MapFormat::IdTech2)
        })
    };
    let four = text(MAX_OPENINGS_LISTED);
    assert!(!four.contains("more."), "{four}");
    let six = text(MAX_OPENINGS_LISTED + 2);
    assert!(six.contains(") and 2 more."), "{six}");
    assert_eq!(six.matches('(').count(), four.matches('(').count());
}

#[test]
fn a_classic_seam_draws_no_warning() {
    let mut map = airlock();
    seam(&mut map, "classic", &[MIDDLE]);
    assert_eq!(warnings(&map.parse()), Vec::<String>::new());
}

#[test]
fn one_hidden_place_in_a_seam_with_no_door_is_enough() {
    // Four walls, open at alternate ends: from the middle a player sees two of
    // the bends and past neither.
    let mut map = MapText::new();
    map.hall([1280.0, 256.0, 128.0]);
    for (i, x) in [240.0, 496.0, 752.0, 1008.0].into_iter().enumerate() {
        let (y0, y1) = if i % 2 == 0 {
            (0.0, 208.0)
        } else {
            (48.0, 256.0)
        };
        map.solid([x, y0, 0.0], [x + 16.0, y1, 128.0]);
    }
    let mut open = map.clone();
    seam(
        &mut map,
        "seamless",
        &[([256.0, 0.0, 0.0], [1008.0, 256.0, 128.0])],
    );
    assert_eq!(warnings(&map.parse()), Vec::<String>::new());

    // The first bend alone sees into the room before it wherever a player is.
    seam(
        &mut open,
        "seamless",
        &[([256.0, 208.0, 0.0], [304.0, 256.0, 128.0])],
    );
    let warnings = warnings(&open.parse());
    assert!(warnings[0].contains("can never cross"), "{warnings:?}");
}

#[test]
fn a_door_that_moves_from_the_start_is_named() {
    let mut map = airlock();
    map.mover("west", &[WEST_DOOR], 100.0);
    moving_door(&mut map, "east", EAST_DOOR);
    seam(&mut map, "seamless", &[MIDDLE]);
    let warnings = warnings(&map.parse());
    // The seam can still be blind once the door has shut, so only the door is.
    let [warning] = warnings.as_slice() else {
        panic!("one warning: {warnings:?}");
    };
    assert!(
        warning.contains("Seam `lock`: kinematic_mover 'east'"),
        "{warning}"
    );
    assert!(
        warning.contains("Set its `start_on_spawn` to 0"),
        "{warning}"
    );
}

#[test]
fn a_door_with_one_waypoint_is_named() {
    let mut map = airlock();
    turning_door(&mut map, "west", WEST_DOOR);
    map.mover("east", &[EAST_DOOR], 100.0);
    seam(&mut map, "seamless", &[MIDDLE]);
    let warnings = warnings(&map.parse());
    let [warning] = warnings.as_slice() else {
        panic!("one warning: {warnings:?}");
    };
    assert!(
        warning.contains("Seam `lock`: kinematic_mover 'west'"),
        "{warning}"
    );
    assert!(warning.contains("second waypoint"), "{warning}");
}

#[test]
fn a_mover_that_closes_no_opening_of_the_seam_is_not_named() {
    // The seam is the west room, behind the west door: the east door, between
    // the two rooms outside it, may move as it likes.
    let mut map = airlock();
    map.mover("west", &[WEST_DOOR], 100.0);
    moving_door(&mut map, "east", EAST_DOOR);
    seam(&mut map, "seamless", &[([0.0; 3], [256.0, 256.0, 128.0])]);
    assert_eq!(warnings(&map.parse()), Vec::<String>::new());

    // Likewise a doorway another door holds shut.
    let mut map = airlock();
    map.mover("west", &[WEST_DOOR], 100.0)
        .mover("east", &[EAST_DOOR], 100.0);
    moving_door(&mut map, "shutter", EAST_DOOR);
    seam(&mut map, "seamless", &[MIDDLE]);
    assert_eq!(warnings(&map.parse()), Vec::<String>::new());

    // Likewise a door between two rooms of the seam.
    let mut map = airlock();
    map.mover("east", &[EAST_DOOR], 100.0);
    moving_door(&mut map, "west", WEST_DOOR);
    seam(&mut map, "seamless", &[([0.0; 3], [752.0, 256.0, 128.0])]);
    assert_eq!(warnings(&map.parse()), Vec::<String>::new());
}

/// A straight corridor open at its east end, with a doorway across it at each of
/// `at`, and a seam from its west end to x 752. Any place in the seam sees out
/// through whichever doorways stand open.
fn corridor(at: &[f64]) -> (MapText, Vec<Box3>) {
    let mut map = MapText::new();
    map.hall([1024.0, 96.0, 128.0]);
    let doors = at
        .iter()
        .map(|&x| {
            map.solid([x, 0.0, 0.0], [x + 16.0, 8.0, 128.0])
                .solid([x, 88.0, 0.0], [x + 16.0, 96.0, 128.0])
                .solid([x, 8.0, 112.0], [x + 16.0, 88.0, 128.0]);
            ([x, 8.0, 0.0], [x + 16.0, 88.0, 112.0])
        })
        .collect();
    seam(&mut map, "seamless", &[([0.0; 3], [752.0, 96.0, 128.0])]);
    (map, doors)
}

#[test]
fn a_door_inside_a_seam_that_alone_hides_the_rest_of_the_map_is_named() {
    let (mut still, doors) = corridor(&[256.0]);
    let mut moving = still.clone();
    still.mover("inner", &[doors[0]], 100.0);
    assert_eq!(warnings(&still.parse()), Vec::<String>::new());

    moving_door(&mut moving, "inner", doors[0]);
    let moving_warnings = warnings(&moving.parse());
    let [warning] = moving_warnings.as_slice() else {
        panic!("one warning: {moving_warnings:?}");
    };
    assert!(
        warning.contains("kinematic_mover 'inner' hides the rest of the map"),
        "{warning}"
    );

    // Either of two would do, so both are named.
    let (mut two, doors) = corridor(&[256.0, 512.0]);
    moving_door(&mut two, "first", doors[0]);
    turning_door(&mut two, "second", doors[1]);
    let warnings = warnings(&two.parse());
    let [first, second] = warnings.as_slice() else {
        panic!("two warnings: {warnings:?}");
    };
    assert!(first.contains("'first' hides the rest"), "{first}");
    assert!(second.contains("'second' hides the rest"), "{second}");
}

#[test]
fn a_door_inside_a_seam_is_not_named_where_one_named_already_hides_it() {
    // Shut, the door at the seam's end hides all the inner one would.
    let (mut map, doors) = corridor(&[256.0, 752.0]);
    moving_door(&mut map, "inner", doors[0]);
    moving_door(&mut map, "end", doors[1]);
    let named = warnings(&map.parse());
    let [warning] = named.as_slice() else {
        panic!("one warning: {named:?}");
    };
    assert!(
        warning.contains("'end' closes an opening of it"),
        "{warning}"
    );
}

#[test]
fn a_door_inside_a_seam_that_hides_nothing_is_not_named_beside_one_that_does() {
    // The hatch is flush with the floor, over a pit too shallow for an eye.
    let (mut map, doors) = corridor(&[256.0]);
    map.solid([512.0, 0.0, 0.0], [600.0, 96.0, 32.0])
        .solid([664.0, 0.0, 0.0], [1024.0, 96.0, 32.0]);
    moving_door(&mut map, "inner", doors[0]);
    moving_door(&mut map, "hatch", ([600.0, 0.0, 24.0], [664.0, 96.0, 32.0]));
    let named = warnings(&map.parse());
    let [warning] = named.as_slice() else {
        panic!("one warning: {named:?}");
    };
    assert!(warning.contains("'inner' hides the rest"), "{warning}");
}

/// The map height of each eye tried at the first seam of `map`, lowest first.
fn eye_heights(map: &MapText, cut: Option<EnvironmentPlane>) -> Vec<i32> {
    let map = map.parse();
    with_inputs(&map, |inputs| {
        let locator = crate::pack::encode_cell_locator(inputs.tree).unwrap();
        let world =
            LevelWorld::visibility_only_from_sections(inputs.cells, inputs.portals, &locator)
                .unwrap();
        let mut brushes = inputs.seams.seams[0].brushes.clone();
        for brush in &mut brushes {
            brush.planes.extend(cut);
        }
        let eyes = player_eyes(&brushes, &inputs.windows[0].seam, &world);
        if let Some(cut) = cut {
            let past = |eye: &&Vec3| Vec3::from(cut.normal).dot(**eye) > cut.distance;
            assert_eq!(eyes.iter().find(past), None);
        }
        let mut heights: Vec<i32> = eyes
            .iter()
            .map(|eye| (eye.y / MapFormat::IdTech2.units_to_meters() as f32).round() as i32)
            .collect();
        heights.sort_unstable();
        heights.dedup();
        heights
    })
}

#[test]
fn eyes_stand_on_the_seams_own_floor_and_reach_up_to_its_ceiling() {
    // Two rooms over one another, the seam in the upper, whose floor is at 160.
    // A player 2 m tall looks from 59 up, and could from 64 and 107 as they
    // jump, but no crouch brings an eye down to 21.
    let mut map = MapText::new();
    map.hall([256.0, 256.0, 288.0])
        .solid([0.0, 0.0, 128.0], [256.0, 256.0, 160.0]);
    seam(
        &mut map,
        "seamless",
        &[([0.0, 0.0, 160.0], [256.0, 256.0, 288.0])],
    );
    assert_eq!(eye_heights(&map, None), [219, 224, 267]);
}

#[test]
fn no_eye_is_tried_past_a_brushs_slanted_side() {
    let mut map = MapText::new();
    map.hall([256.0, 256.0, 128.0]);
    seam(&mut map, "seamless", &[([0.0; 3], [256.0, 256.0, 128.0])]);
    // Upright, through the brush's middle, whose corner is the origin.
    let mut middle = Vec3::ZERO;
    with_inputs(&map.parse(), |inputs| {
        let brush = &inputs.seams.seams[0].brushes[0];
        middle = (Vec3::from(brush.aabb_min) + Vec3::from(brush.aabb_max)) * 0.5;
    });
    let normal = Vec3::new(1.0, 0.0, 1.0).normalize();
    let slant = EnvironmentPlane {
        normal: normal.to_array(),
        distance: normal.dot(middle),
    };
    assert_eq!(eye_heights(&map, Some(slant)), [59, 64, 107]);
}

#[test]
fn a_seam_with_no_place_to_stand_draws_no_warning() {
    // In solid, with a window by its prefetch region alone.
    let mut map = MapText::new();
    map.hall([256.0, 256.0, 128.0])
        .solid([0.0, 0.0, 0.0], [64.0, 256.0, 128.0]);
    seam(
        &mut map,
        "seamless",
        &[([16.0, 16.0, 16.0], [48.0, 240.0, 112.0])],
    );
    map.brush_entity(
        "level_seam_prefetch",
        &[("seam", "lock")],
        &[([64.0, 0.0, 0.0], [256.0, 256.0, 128.0])],
    );
    let map = map.parse();
    assert_eq!(with_inputs(&map, |inputs| inputs.windows.len()), 1);
    assert_eq!(warnings(&map), Vec::<String>::new());
}

#[test]
fn a_seam_under_a_players_eye_says_to_draw_it_to_the_ceiling() {
    // A pit 48 units deep, its closed hatch flush with the floor around it, and a
    // seam that fills the pit under the hatch. An eye 1.5 m over the pit's floor
    // is above the hatch.
    const PIT: Box3 = ([256.0, 256.0, 0.0], [384.0, 384.0, 40.0]);
    let mut map = MapText::new();
    map.hall([640.0, 640.0, 176.0])
        .solid([0.0, 0.0, 0.0], [256.0, 640.0, 48.0])
        .solid([384.0, 0.0, 0.0], [640.0, 640.0, 48.0])
        .solid([256.0, 0.0, 0.0], [384.0, 256.0, 48.0])
        .solid([256.0, 384.0, 0.0], [384.0, 640.0, 48.0])
        .mover(
            "hatch",
            &[([256.0, 256.0, 40.0], [384.0, 384.0, 48.0])],
            100.0,
        );
    seam(&mut map, "seamless", &[PIT]);
    let warnings = warnings(&map.parse());
    let [warning] = warnings.as_slice() else {
        panic!("one warning: {warnings:?}");
    };
    assert!(warning.contains("Seam `lock` can never cross"), "{warning}");
    assert!(
        warning.contains("Draw the brushes from the floor to the ceiling"),
        "{warning}"
    );
}

#[test]
fn a_map_that_is_one_space_says_so() {
    let mut map = MapText::new();
    map.hall([640.0, 640.0, 128.0]);
    seam(&mut map, "seamless", &[([0.0; 3], [640.0, 640.0, 128.0])]);
    let warnings = warnings(&map.parse());
    let [warning] = warnings.as_slice() else {
        panic!("one warning: {warnings:?}");
    };
    assert!(
        warning.contains("no space in this map opens into another"),
        "{warning}"
    );
    assert!(!warning.contains("Too much is in view"), "{warning}");
}

#[test]
fn a_seam_with_both_faults_logs_both() {
    let mut map = airlock();
    turning_door(&mut map, "west", WEST_DOOR);
    seam(&mut map, "seamless", &[MIDDLE]);
    let capture = LogCapture::start();
    with_inputs(&map.parse(), |inputs| {
        warn(&check(inputs).unwrap(), inputs, MapFormat::IdTech2);
    });
    capture.assert_logged_once(Level::Warn, "Seam `lock` can never cross");
    capture.assert_logged_once(Level::Warn, "Seam `lock`: kinematic_mover 'west'");
}

#[test]
fn a_seam_drawn_past_its_doors_is_not_blind_with_them_open() {
    let mut map = airlock();
    map.mover("west", &[WEST_DOOR], 100.0)
        .mover("east", &[EAST_DOOR], 100.0);
    // 40 units into each room beside the lock.
    seam(
        &mut map,
        "seamless",
        &[([216.0, 0.0, 0.0], [808.0, 256.0, 128.0])],
    );
    let map = map.parse();
    let (shut, open) = with_inputs(&map, |inputs| {
        let locator = crate::pack::encode_cell_locator(inputs.tree).unwrap();
        let world =
            LevelWorld::visibility_only_from_sections(inputs.cells, inputs.portals, &locator)
                .unwrap();
        let seam = &inputs.windows[0].seam;
        let eyes = player_eyes(&inputs.seams.seams[0].brushes, seam, &world);
        let doors = sealed_by(inputs.movers.unwrap().movers.iter(), inputs.portals);
        let mut scratch = PortalWalkScratch::new();
        let mut blind_eyes = |closed: &[bool]| {
            eyes.iter()
                .filter(|&&eye| blind(eye, seam, &world, closed, &mut scratch) == Blind::Blind)
                .count()
        };
        (blind_eyes(&doors), blind_eyes(&vec![false; doors.len()]))
    });
    assert!(shut > 0, "shut, the doors hide the lock's middle");
    assert_eq!(open, 0, "open, every place in the seam sees past it");
}

#[test]
fn a_walk_with_no_answer_says_so() {
    let mut map = airlock();
    seam(&mut map, "seamless", &[MIDDLE]);
    let fault = SeamSightFault::NeverBlind {
        eyes: 3,
        best_eye: Vec3::ZERO,
        openings: Vec::new(),
    };
    let text = with_inputs(&map.parse(), |inputs| {
        warning(0, &fault, inputs, MapFormat::IdTech2)
    });
    assert!(text.contains("Too much is in view from it to tell where, as from (0, 0, 0)."));
}

#[test]
fn the_dev_seam_pairs_draw_no_warning() {
    for pair in ["airlock", "dock", "horde", "oversized", "puzzle", "stress"] {
        for side in ["a", "b"] {
            let path = format!("../../content/dev/maps/{pair}-seam-{side}.map");
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
            let map = crate::parse::parse_map_file(&path, MapFormat::IdTech2).unwrap();
            assert_eq!(warnings(&map), Vec::<String>::new(), "{pair}-seam-{side}");
        }
    }
}
