// Leaks through see-through brushes: which one a way out crosses, against the
// same brush opaque, on the leak fixture whose hall has a window to the void.
// See: context/lib/testing_guide.md

use glam::DVec3;
use postretro_test_log_capture::LogCapture;

use super::*;
use crate::map_data::MapData;
use crate::map_format::MapFormat;
use crate::pipeline::runtime_cells;

/// The window through the hall's outermost wall, in map units.
const WINDOW: ([i32; 3], [i32; 3]) = ([256, 96, 32], [272, 160, 96]);

fn box_brush((min, max): ([i32; 3], [i32; 3])) -> String {
    let ([x0, y0, z0], [x1, y1, z1]) = (min, max);
    format!(
        "{{\n\
         ( {x0} 0 0 ) ( {x0} 1 0 ) ( {x0} 0 1 ) grate 0 0 0 1 1\n\
         ( {x1} 0 0 ) ( {x1} 0 1 ) ( {x1} 1 0 ) grate 0 0 0 1 1\n\
         ( 0 {y0} 0 ) ( 0 {y0} 1 ) ( 1 {y0} 0 ) grate 0 0 0 1 1\n\
         ( 0 {y1} 0 ) ( 1 {y1} 0 ) ( 0 {y1} 1 ) grate 0 0 0 1 1\n\
         ( 0 0 {z0} ) ( 1 0 {z0} ) ( 0 1 {z0} ) grate 0 0 0 1 1\n\
         ( 0 0 {z1} ) ( 0 1 {z1} ) ( 1 0 {z1} ) grate 0 0 0 1 1\n\
         }}\n"
    )
}

/// The `opened` fixture with `boxes` as its first brushes, all see-through or
/// all opaque, and what the test finds for its one light.
fn check_with(boxes: &[([i32; 3], [i32; 3])], see_through: bool) -> (MapData, LeakCheck) {
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/leaks/opened.map");
    let text = std::fs::read_to_string(fixture)
        .expect("the fixture reads")
        .replace("\r\n", "\n");
    let world = "\"classname\" \"worldspawn\"\n";
    assert_eq!(text.matches(world).count(), 1);
    let brushes: String = boxes.iter().copied().map(box_brush).collect();
    let dir = tempfile::tempdir().expect("a map folder");
    let path = dir.path().join("plugged.map");
    std::fs::write(&path, text.replacen(world, &format!("{world}{brushes}"), 1))
        .expect("the map writes");
    let map = crate::parse::parse_map_file(&path, MapFormat::IdTech2).expect("parses");
    let flags: Vec<bool> = (0..map.brush_volumes.len())
        .map(|brush| see_through && brush < boxes.len())
        .collect();
    let check = check_flagged(&map, &flags);
    assert_eq!(check.outcomes.len(), 1, "the hall's light");
    (map, check)
}

/// What the test finds for every seed of `map`, its brushes see-through where
/// `flags` says so.
fn check_flagged(map: &MapData, flags: &[bool]) -> LeakCheck {
    let partition = runtime_cells::partition_with_occluders(
        &map.brush_volumes,
        flags,
        &map.kinematic_movers,
        &map.seams,
        runtime_cells::quake_pitch_m(),
    )
    .expect("partitions");
    check(
        &partition.result.tree,
        &partition.void_reach,
        &map.brush_volumes,
        flags,
        map.leak_seeds.iter().map(|seed| seed.point),
    )
}

/// The see-through brushes the light's way out crosses, nearest first.
fn crossed_by_the_light(boxes: &[([i32; 3], [i32; 3])]) -> Vec<usize> {
    match &check_with(boxes, true).1.outcomes[0] {
        SeedOutcome::Leaks { see_through, .. } => see_through.clone(),
        other => panic!("expected a leak, got {other:?}"),
    }
}

#[test]
fn a_window_closed_by_a_see_through_brush_alone_leaks_naming_it() {
    assert_eq!(crossed_by_the_light(&[WINDOW]), [0]);
    let (_, opaque) = check_with(&[WINDOW], false);
    assert_eq!(opaque.outcomes, [SeedOutcome::Sealed]);
}

// Its volume lies wholly past the last portal centre a report shows.
#[test]
fn a_pane_flush_on_the_outside_of_the_window_is_named() {
    let outside = ([272, 80, 16], [280, 176, 112]);
    assert_eq!(crossed_by_the_light(&[outside]), [0]);
    let (_, opaque) = check_with(&[outside], false);
    assert_eq!(opaque.outcomes, [SeedOutcome::Sealed]);
}

#[test]
fn two_panes_meeting_on_the_way_out_are_both_named() {
    let (min, max) = WINDOW;
    let halves = [(min, [max[0], 128, max[2]]), ([min[0], 128, min[2]], max)];
    assert_eq!(crossed_by_the_light(&halves), [0, 1]);
}

#[test]
fn brushes_are_named_in_the_order_the_way_out_crosses_them() {
    let fence = ([190, 64, 0], [200, 192, 128]);
    assert_eq!(crossed_by_the_light(&[WINDOW, fence]), [1, 0]);
}

#[test]
fn a_see_through_brush_off_the_way_out_is_not_named() {
    let aside = ([8, 8, 0], [24, 24, 32]);
    assert_eq!(crossed_by_the_light(&[aside]), [0_usize; 0]);
}

#[test]
fn the_warning_and_the_gate_name_the_see_through_brush_by_place_and_texture() {
    let (map, check) = check_with(&[WINDOW], true);
    let name = |brush: usize| format!("{} ('grate')", map.brush_source_labels[brush]);
    let capture = LogCapture::start();
    warn_leaks(&check, &map.leak_seeds, &name);
    capture.assert_logged_once(
        log::Level::Warn,
        "Leak: entity 2 'light' at origin \"128 128 64\" is reachable from outside",
    );
    capture.assert_logged_once(
        log::Level::Warn,
        "entity 0 'worldspawn' brush 0 ('grate'). If one of these is all that closes an opening, \
         put an opaque brush behind it.",
    );
    let error = fail_on_leak(&check, &map.leak_seeds, &name).expect_err("a leak fails");
    assert!(
        error
            .to_string()
            .ends_with("through see-through entity 0 'worldspawn' brush 0 ('grate')"),
        "{error}"
    );
}

// The `sealed` room with every brush see-through: no solid is left, so no tree
// and no portal. The straight way out leaves through the ceiling, brush 1.
#[test]
fn a_seed_in_a_room_of_see_through_brushes_alone_leaks_naming_the_one_in_its_way() {
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/leaks/sealed.map");
    let mut map = crate::parse::parse_map_file(&fixture, MapFormat::IdTech2).expect("parses");
    let mut beyond = map.leak_seeds[0].clone();
    beyond.point += DVec3::splat(100.0);
    map.leak_seeds.push(beyond);

    let check = check_flagged(&map, &vec![true; map.brush_volumes.len()]);
    assert_eq!(
        check.outcomes,
        [
            SeedOutcome::Leaks {
                path: Vec::new(),
                see_through: vec![1],
            },
            SeedOutcome::Outside,
        ]
    );
    let sealed = check_flagged(&map, &vec![false; map.brush_volumes.len()]);
    assert_eq!(sealed.outcomes, [SeedOutcome::Sealed, SeedOutcome::Outside]);
}

/// A 1 m cube at the origin's positive corner.
fn cube() -> BrushVolume {
    let plane = |normal: DVec3, distance: f64| crate::map_data::BrushPlane { normal, distance };
    BrushVolume {
        planes: vec![
            plane(DVec3::X, 1.0),
            plane(DVec3::NEG_X, 0.0),
            plane(DVec3::Y, 1.0),
            plane(DVec3::NEG_Y, 0.0),
            plane(DVec3::Z, 1.0),
            plane(DVec3::NEG_Z, 0.0),
        ],
        sides: Vec::new(),
        aabb: Aabb {
            min: DVec3::ZERO,
            max: DVec3::ONE,
        },
    }
}

#[test]
fn a_way_out_crosses_a_brush_it_runs_through_and_not_one_it_touches() {
    let cube = cube();
    let crosses = |a: [f64; 3], b: [f64; 3]| {
        enters_at(&cube, DVec3::from_array(a), DVec3::from_array(b)).is_some()
    };
    assert!(crosses([-1.0, 0.5, 0.5], [2.0, 0.5, 0.5]), "through it");
    assert!(crosses([0.5, 0.5, 0.5], [2.0, 0.5, 0.5]), "from inside it");
    assert!(crosses([-1.0, 1.0, 0.5], [2.0, 1.0, 0.5]), "along a face");
    assert!(!crosses([-1.0, 0.5, 0.5], [-0.5, 0.5, 0.5]), "short of it");
    assert!(!crosses([-1.0, 1.1, 0.5], [2.0, 1.1, 0.5]), "beside it");
    assert!(!crosses([0.0, 2.0, 0.5], [2.0, 0.0, 0.5]), "at a corner");
}
