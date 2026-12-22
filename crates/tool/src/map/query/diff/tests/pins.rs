//! Pins that `diff` pairs objects by data and reports each change as one
//! line, for cases that need no texture lookup.
//!
//! See: context/lib/build_pipeline.md §Read surface

use super::super::tests::diff;
use super::fixtures::*;
use crate::map::test_maps::cuboid;

fn none() -> Vec<String> {
    Vec::new()
}

/// `diff a b`, and that `diff b a` mirrors it line for line.
fn both_ways(a: &str, b: &str) -> Vec<String> {
    let forward = diff(a, b);
    let backward = diff(b, a);
    let mirrored: Vec<String> = forward
        .iter()
        .map(|line| {
            if let Some(rest) = line.strip_prefix("- ") {
                format!("+ {rest}")
            } else if let Some(rest) = line.strip_prefix("+ ") {
                format!("- {rest}")
            } else {
                line.clone()
            }
        })
        .collect();
    let mut sorted_back: Vec<String> = backward
        .iter()
        .filter(|l| !l.starts_with("~ "))
        .cloned()
        .collect();
    let mut sorted_mirror: Vec<String> = mirrored
        .iter()
        .filter(|l| !l.starts_with("~ "))
        .cloned()
        .collect();
    sorted_back.sort();
    sorted_mirror.sort();
    assert_eq!(
        sorted_back, sorted_mirror,
        "diff b a does not mirror diff a b"
    );
    assert_eq!(
        backward.iter().filter(|l| l.starts_with("~ ")).count(),
        forward.iter().filter(|l| l.starts_with("~ ")).count(),
        "diff b a pairs differently"
    );
    forward
}

#[test]
fn diff_reorder_empty_and_labelled_move_reports_keys() {
    let a = map(&[
        ws(&[cube([0.0; 3], 64.0), cube([100.0, 0.0, 0.0], 32.0)]),
        light(
            [10.0, 10.0, 10.0],
            &[("label", "lamp"), ("_color", "255 0 0")],
        ),
        light([20.0, 10.0, 10.0], &[]),
    ]);
    let reordered = map(&[
        ws(&[cube([100.0, 0.0, 0.0], 32.0), cube([0.0; 3], 64.0)]),
        light([20.0, 10.0, 10.0], &[]),
        light(
            [10.0, 10.0, 10.0],
            &[("_color", "255 0 0"), ("label", "lamp")],
        ),
    ]);
    assert_eq!(diff(&a, &reordered), none());
    let moved = map(&[
        ws(&[cube([0.0; 3], 64.0), cube([100.0, 0.0, 0.0], 32.0)]),
        light(
            [50.0, 10.0, 10.0],
            &[("label", "lamp"), ("_color", "0 255 0")],
        ),
        light([20.0, 10.0, 10.0], &[]),
    ]);
    assert_eq!(
        diff(&a, &moved),
        ["~ label:lamp -> label:lamp: keys[_color], moved"]
    );
}

#[test]
fn diff_reports_keys_changed_and_faces_retextured() {
    let a = map(&[
        ws(&[textured_box(
            [0.0; 3],
            [64.0; 3],
            "metal/plate",
            NO_OFFSETS,
            1.0,
            false,
        )]),
        light([10.0, 10.0, 10.0], &[("_color", "255 0 0")]),
    ]);
    let recoloured = map(&[
        ws(&[textured_box(
            [0.0; 3],
            [64.0; 3],
            "metal/plate",
            NO_OFFSETS,
            1.0,
            false,
        )]),
        light([10.0, 10.0, 10.0], &[("_color", "0 0 255")]),
    ]);
    assert_eq!(
        diff(&a, &recoloured),
        ["~ light@10,10,10 -> light@10,10,10: keys[_color]"]
    );
    let retextured = map(&[
        ws(&[textured_box(
            [0.0; 3],
            [64.0; 3],
            "metal/rust",
            NO_OFFSETS,
            1.0,
            false,
        )]),
        light([10.0, 10.0, 10.0], &[("_color", "255 0 0")]),
    ]);
    assert_eq!(
        diff(&a, &retextured),
        ["~ brush[0,0,0..64,64,64] -> brush[0,0,0..64,64,64]: retextured"]
    );
    let mut offsets = NO_OFFSETS;
    offsets[3] = [8.0, 0.0];
    let realigned = map(&[
        ws(&[textured_box(
            [0.0; 3],
            [64.0; 3],
            "metal/plate",
            offsets,
            1.0,
            false,
        )]),
        light([10.0, 10.0, 10.0], &[("_color", "255 0 0")]),
    ]);
    assert_eq!(
        diff(&a, &realigned),
        ["~ brush[0,0,0..64,64,64] -> brush[0,0,0..64,64,64]: retextured"]
    );
}

#[test]
fn diff_texture_locked_move_reports_moved_only() {
    let a = map(&[ws(&[textured_box(
        [0.0; 3],
        [64.0; 3],
        "metal/plate",
        NO_OFFSETS,
        1.0,
        false,
    )])]);
    let offsets = locked_offsets([24.0, 0.0, 0.0], [1.0, 1.0], 1.0, false);
    let b = map(&[ws(&[textured_box(
        [24.0, 0.0, 0.0],
        [88.0, 64.0, 64.0],
        "metal/plate",
        offsets,
        1.0,
        false,
    )])]);
    assert_eq!(
        diff(&a, &b),
        ["~ brush[0,0,0..64,64,64] -> brush[24,0,0..88,64,64]: moved"]
    );
}

/// A Valve 220 face holding a rotation so far below 0 that TrenchBroom's
/// `normalize_degrees` never brings it into `[0, 360)`: `diff` reading it
/// across a move ends, and reports the brush moved.
#[test]
fn diff_ends_on_a_rotation_trenchbroom_never_turns() {
    let at = |min: [f64; 3], max: [f64; 3]| {
        map(&[ws(&[cuboid(min, max, ["wall"; 6])])]).replace(
            "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
            "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] -1e10 1 1",
        )
    };
    let before = at([0.0; 3], [64.0; 3]);
    assert!(before.contains("-1e10"), "{before}");
    let lines = diff(&before, &at([16.0, 0.0, 0.0], [80.0, 64.0, 64.0]));
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("~ brush[0,0,0..64,64,64] -> brush[16,0,0..80,64,64]: "),
        "{lines:?}"
    );
}

#[test]
fn diff_translated_copies_pair_only_on_one_translation() {
    let a = map(&[ws(&[]), light([0.0; 3], &[("_color", "1 1 1")])]);
    let b = map(&[ws(&[]), light([30.0, 0.0, 0.0], &[("_color", "1 1 1")])]);
    assert_eq!(diff(&a, &b), ["~ light@0,0,0 -> light@30,0,0: moved"]);
    let two = map(&[ws(&[]), light([0.0; 3], &[]), light([100.0, 0.0, 0.0], &[])]);
    let apart = map(&[
        ws(&[]),
        light([10.0, 0.0, 0.0], &[]),
        light([100.0, 20.0, 0.0], &[]),
    ]);
    assert_eq!(
        diff(&two, &apart),
        [
            "- light@0,0,0",
            "- light@100,0,0",
            "+ light@10,0,0",
            "+ light@100,20,0"
        ]
    );
    let together = map(&[
        ws(&[]),
        light([10.0, 5.0, 0.0], &[]),
        light([110.0, 5.0, 0.0], &[]),
    ]);
    assert_eq!(
        diff(&two, &together),
        [
            "~ light@0,0,0 -> light@10,5,0: moved",
            "~ light@100,0,0 -> light@110,5,0: moved"
        ]
    );
}

#[test]
/// Research pin R-1 (context/plans/done/E26--map-cli-read-surface/research.md).
fn diff_ignores_a_respelled_save_with_no_object_change() {
    let a = map(&[
        ws(&[textured_box(
            [0.0; 3],
            [64.0; 3],
            "metal/plate",
            NO_OFFSETS,
            1.0,
            false,
        )]),
        light([8.0, 8.0, 8.0], &[("_color", "1 2 3"), ("light", "300")]),
    ]);
    let respelled = a
        .replace("( 64 ", "( 64.0 ")
        .replace(" 0 )", " -0 )")
        .replace(
            "\"_color\" \"1 2 3\"\n\"light\" \"300\"",
            "\"light\" \"300\"\n\"_color\" \"1 2 3\"",
        );
    let mut lines: Vec<&str> = respelled.lines().collect();
    // Reverse the face lines inside the brush.
    let first = lines
        .iter()
        .position(|line| line.starts_with('('))
        .expect("face lines");
    lines[first..first + 6].reverse();
    let crlf = lines.join("\r\n") + "\r\n";
    assert_ne!(crlf, a);
    assert_eq!(diff(&a, &crlf), none());
}

#[test]
/// Research pin R-2 (context/plans/done/E26--map-cli-read-surface/research.md).
fn diff_reports_one_light_replaced_by_two_translated_lights_as_remove_and_adds() {
    let a = map(&[ws(&[]), light([0.0; 3], &[])]);
    let b = map(&[
        ws(&[]),
        light([40.0, 0.0, 0.0], &[]),
        light([0.0, 70.0, 0.0], &[]),
    ]);
    assert_eq!(
        both_ways(&a, &b),
        ["- light@0,0,0", "+ light@40,0,0", "+ light@0,70,0"]
    );
}

#[test]
/// Research pin R-3 (context/plans/done/E26--map-cli-read-surface/research.md).
fn diff_reports_identical_objects_in_unequal_numbers_with_a_twin_count() {
    let lights = |count: usize| {
        let mut entities = vec![ws(&[])];
        entities.extend((0..count).map(|_| light([5.0; 3], &[])));
        map(&entities)
    };
    assert_eq!(diff(&lights(3), &lights(2)), ["- light@5,5,5~3"]);
    assert_eq!(diff(&lights(0), &lights(1)), ["+ light@5,5,5"]);
    assert_eq!(diff(&lights(1), &lights(0)), ["- light@5,5,5"]);
}

fn three_bricks() -> Vec<String> {
    vec![
        cube([0.0; 3], 16.0),
        cube([32.0, 0.0, 0.0], 16.0),
        cube([64.0, 0.0, 0.0], 16.0),
    ]
}

#[test]
/// Research pin R-14 (context/plans/done/E26--map-cli-read-surface/research.md).
fn diff_reports_grouping_then_ungrouping_world_brushes_as_container_changes() {
    let one = map(&[ws(&three_bricks())]);
    let two = map(&[
        ws(&[]),
        group(
            "4",
            "Unnamed",
            &[("_tb_linked_group_id", "g4")],
            &three_bricks(),
        ),
    ]);
    let three = map(&[ws(&three_bricks())]);
    let grouped = diff(&one, &two);
    assert_eq!(
        grouped,
        [
            "~ brush[0,0,0..16,16,16] -> brush[0,0,0..16,16,16]: container[layer#default->group#4]",
            "~ brush[32,0,0..48,16,16] -> brush[32,0,0..48,16,16]: container[layer#default->group#4]",
            "~ brush[64,0,0..80,16,16] -> brush[64,0,0..80,16,16]: container[layer#default->group#4]",
            "+ group#4",
        ]
    );
    let ungrouped = diff(&two, &three);
    assert_eq!(ungrouped.last().map(String::as_str), Some("- group#4"));
    assert_eq!(ungrouped.len(), 4);
}

#[test]
/// Research pin R-17 (context/plans/done/E26--map-cli-read-surface/research.md).
fn diff_pairs_by_data_when_a_name_repeats_in_both_files() {
    let door =
        |at: f64, colour: &str| light([at, 0.0, 0.0], &[("name", "door"), ("_color", colour)]);
    let a = map(&[ws(&[]), door(0.0, "255 0 0"), door(50.0, "0 0 255")]);
    let b = map(&[ws(&[]), door(50.0, "0 0 255"), door(0.0, "0 255 0")]);
    assert_eq!(diff(&a, &b), ["~ light@0,0,0 -> light@0,0,0: keys[_color]"]);
}

#[test]
/// Research pin R-18 (context/plans/done/E26--map-cli-read-surface/research.md).
fn diff_reports_one_moved_object_in_a_row_of_identical_objects_as_moved_only() {
    let row = |moved: bool| {
        let shift = |index: usize| if moved && index == 2 { 500.0 } else { 0.0 };
        let mut world = Vec::new();
        let mut entities = Vec::new();
        for index in 0..5 {
            let at = index as f64 * 40.0;
            world.push(cube([at + shift(index), 100.0, 0.0], 16.0));
            entities.push(light([at + shift(index), 0.0, 0.0], &[]));
        }
        let mut all = vec![ws(&world)];
        all.extend(entities);
        map(&all)
    };
    assert_eq!(
        diff(&row(false), &row(true)),
        [
            "~ brush[80,100,0..96,116,16] -> brush[580,100,0..596,116,16]: moved",
            "~ light@80,0,0 -> light@580,0,0: moved",
        ]
    );
}

#[test]
/// Research pin R-19 (context/plans/done/E26--map-cli-read-surface/research.md).
fn diff_reports_grouped_point_entities_then_a_layer_move_as_container_changes() {
    let lights = |extra: [&[(&str, &str)]; 3]| -> Vec<String> {
        (0..3)
            .map(|index| light([index as f64 * 10.0, 0.0, 0.0], extra[index]))
            .collect()
    };
    let mut one = vec![ws(&[])];
    one.extend(lights([&[], &[], &[]]));
    let in_group: &[(&str, &str)] = &[("_tb_group", "7")];
    let mut two = vec![ws(&[]), group("7", "lamps", &[], &[])];
    two.extend(lights([in_group, in_group, in_group]));
    let in_layer: &[(&str, &str)] = &[("_tb_layer", "8")];
    let mut three = vec![
        ws(&[]),
        group("7", "lamps", &[], &[]),
        layer("8", "spare", &[]),
    ];
    three.extend(lights([in_group, in_group, in_layer]));
    let (one, two, three) = (map(&one), map(&two), map(&three));
    assert_eq!(
        diff(&one, &two),
        [
            "~ light@0,0,0 -> light@0,0,0: container[layer#default->group#7]",
            "~ light@10,0,0 -> light@10,0,0: container[layer#default->group#7]",
            "~ light@20,0,0 -> light@20,0,0: container[layer#default->group#7]",
            "+ group#7",
        ]
    );
    assert_eq!(
        diff(&two, &three),
        [
            "~ light@20,0,0 -> light@20,0,0: container[group#7->layer#8]",
            "+ layer#8"
        ]
    );
}

#[test]
/// Research pin R-20 (context/plans/done/E26--map-cli-read-surface/research.md).
fn diff_reports_a_brush_added_to_the_world_as_added_only() {
    let a = map(&[ws(&[cube([0.0; 3], 64.0)])]);
    let b = map(&[ws(&[cube([0.0; 3], 64.0), cube([500.0, 0.0, 0.0], 64.0)])]);
    assert_eq!(diff(&a, &b), ["+ brush[500,0,0..564,64,64]"]);
}

#[test]
/// Research pin R-25 (context/plans/done/E26--map-cli-read-surface/research.md).
fn diff_reports_a_brush_reshaped_within_its_bounds_as_reshaped() {
    // The cube's own faces, plus one plane cutting a vertical edge.
    let bevel =
        crate::map::test_maps::planes_brush(&[([1.0, 1.0, 0.0], [64.0, 48.0, 0.0])], "wall");
    let bevelled = format!("{}{bevel}", cube([0.0; 3], 64.0));
    let a = map(&[ws(&[cube([0.0; 3], 64.0)])]);
    let b = map(&[ws(&[bevelled])]);
    assert_eq!(
        diff(&a, &b),
        ["~ brush[0,0,0..64,64,64] -> brush[0,0,0..64,64,64]: reshaped"]
    );
}

#[test]
/// Research pin R-31 (context/plans/done/E26--map-cli-read-surface/research.md).
fn diff_reports_a_brush_moved_between_brush_entities_as_an_owner_change() {
    let door_brushes = [
        cube([0.0; 3], 16.0),
        block([16.0, 0.0, 0.0], [48.0, 16.0, 16.0]),
    ];
    let a = map(&[
        ws(&[]),
        ent(
            &[("classname", "func_door"), ("name", "door_a")],
            &door_brushes,
        ),
    ]);
    let b = map(&[
        ws(&[door_brushes[1].clone()]),
        ent(
            &[("classname", "func_door"), ("name", "door_a")],
            &door_brushes[..1],
        ),
    ]);
    assert_eq!(
        diff(&a, &b),
        [
            "~ name:door_a -> name:door_a: reshaped",
            "~ brush[16,0,0..48,16,16] -> brush[16,0,0..48,16,16]: owner[name:door_a->worldspawn]",
        ]
    );
    let c = map(&[
        ws(&[]),
        ent(
            &[("classname", "func_door"), ("name", "door_a")],
            &door_brushes[..1],
        ),
        ent(&[("classname", "func_door")], &door_brushes[1..]),
    ]);
    assert_eq!(
        diff(&b, &c),
        [
            "~ brush[16,0,0..48,16,16] -> brush[16,0,0..48,16,16]: owner[worldspawn->func_door[16,0,0..48,16,16]]",
            "+ func_door[16,0,0..48,16,16]",
        ]
    );
}

#[test]
/// Research pin R-32 (context/plans/done/E26--map-cli-read-surface/research.md).
fn diff_reports_world_growth_beside_a_worldspawn_key_change() {
    let a = map(&[ws_keys(
        &[("data_script", "../scripts/a.ts")],
        &[cube([0.0; 3], 64.0)],
    )]);
    let b = map(&[ws_keys(
        &[("data_script", "../scripts/b.ts")],
        &[cube([0.0; 3], 64.0), cube([500.0, 0.0, 0.0], 64.0)],
    )]);
    assert_eq!(
        diff(&a, &b),
        [
            "~ worldspawn -> worldspawn: keys[data_script]",
            "+ brush[500,0,0..564,64,64]"
        ]
    );
}

#[test]
/// Research pin R-33 (context/plans/done/E26--map-cli-read-surface/research.md).
fn diff_reports_a_recoloured_light_in_a_tied_pair_as_a_keys_change() {
    let a = map(&[
        ws(&[]),
        light([5.0; 3], &[("_color", "255 0 0")]),
        light([5.0; 3], &[("_color", "0 0 255")]),
    ]);
    let b = map(&[
        ws(&[]),
        light([5.0; 3], &[("_color", "0 255 0")]),
        light([5.0; 3], &[("_color", "0 0 255")]),
    ]);
    assert_eq!(
        diff(&a, &b),
        ["~ light@5,5,5~1 -> light@5,5,5~1: keys[_color]"]
    );
}

#[test]
/// Research pin R-38 (context/plans/done/E26--map-cli-read-surface/research.md).
fn diff_ignores_a_plane_respelled_by_other_points() {
    for standard in [false, true] {
        let a = map(&[ws(&[textured_box(
            [0.0; 3],
            [64.0; 3],
            "metal/plate",
            NO_OFFSETS,
            1.0,
            standard,
        )])]);
        // The top face's three points slid along its plane.
        let top = a
            .lines()
            .find(|line| line.starts_with("( 64 64 64 )"))
            .expect("the top face")
            .to_string();
        let moved = top.replacen(
            "( 64 64 64 ) ( 64 65 64 ) ( 65 64 64 )",
            "( 10 20 64 ) ( 10 30 64 ) ( 20 20 64 )",
            1,
        );
        assert_ne!(top, moved, "the fixture names the top face");
        let b = a.replace(&top, &moved);
        assert_eq!(diff(&a, &b), none(), "standard: {standard}");
    }
}
