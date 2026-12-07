//! `diff` pins on pairing entities and their brushes.
//!
//! See: context/lib/testing_guide.md

use super::super::tests::diff;
use super::fixtures::*;

fn mirror(lines: &[String]) -> Vec<String> {
    let mut flipped: Vec<String> = lines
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
    flipped.sort();
    flipped
}

fn sorted(mut lines: Vec<String>) -> Vec<String> {
    lines.sort();
    lines
}

fn door(keys: &[(&str, &str)], brushes: &[String]) -> String {
    let mut all = vec![("classname", "func_door")];
    all.extend_from_slice(keys);
    ent(&all, brushes)
}

fn volume(class: &str, keys: &[(&str, &str)], brushes: &[String]) -> String {
    let mut all = vec![("classname", class)];
    all.extend_from_slice(keys);
    ent(&all, brushes)
}

#[test]
fn pin_r60_a_brush_entity_rekeyed() {
    let brushes = [cube([0.0; 3], 16.0), cube([16.0, 0.0, 0.0], 16.0)];
    let a = map(&[ws(&[]), door(&[("speed", "100")], &brushes)]);
    let b = map(&[ws(&[]), door(&[("speed", "200")], &brushes)]);
    assert_eq!(
        diff(&a, &b),
        ["~ func_door[0,0,0..32,16,16] -> func_door[0,0,0..32,16,16]: keys[speed]"]
    );
    let named = |at: f64, colour: &str| {
        door(
            &[("name", "door"), ("_color", colour)],
            &[cube([at, 0.0, 0.0], 16.0)],
        )
    };
    let a = map(&[ws(&[]), named(0.0, "255 0 0"), named(50.0, "0 0 255")]);
    let b = map(&[ws(&[]), named(50.0, "0 0 255"), named(0.0, "0 255 0")]);
    assert_eq!(
        diff(&a, &b),
        ["~ func_door[0,0,0..16,16,16] -> func_door[0,0,0..16,16,16]: keys[_color]"]
    );
}

#[test]
fn pin_r64_equal_key_brush_entities() {
    let trigger = |at: f64| {
        volume(
            "trigger_volume",
            &[("fire_mode", "once")],
            &[cube([at, 0.0, 0.0], 16.0)],
        )
    };
    let a = map(&[ws(&[]), trigger(0.0), trigger(100.0), trigger(200.0)]);
    let b = map(&[ws(&[]), trigger(0.0), trigger(200.0)]);
    assert_eq!(
        diff(&a, &b),
        [
            "- trigger_volume[100,0,0..116,16,16]",
            "- brush[100,0,0..116,16,16]"
        ]
    );
    let fog = |at: f64| volume("fog_volume", &[], &[cube([at, 0.0, 0.0], 16.0)]);
    let one = map(&[ws(&[]), fog(0.0)]);
    let two = map(&[ws(&[]), fog(0.0), fog(300.0)]);
    let added = diff(&one, &two);
    assert_eq!(
        added,
        [
            "+ fog_volume[300,0,0..316,16,16]",
            "+ brush[300,0,0..316,16,16]"
        ]
    );
    assert_eq!(sorted(diff(&two, &one)), mirror(&added));
    let region = |name: &str, at: f64| {
        volume(
            "map_region",
            &[("name", name)],
            &[cube([at, 0.0, 0.0], 64.0)],
        )
    };
    let yards = map(&[
        ws(&[]),
        region("hall", 0.0),
        region("yard", 100.0),
        region("yard", 200.0),
    ]);
    let reversed = map(&[
        ws(&[]),
        region("hall", 0.0),
        region("yard", 200.0),
        region("yard", 100.0),
    ]);
    assert!(diff(&yards, &reversed).is_empty());
}

#[test]
fn pin_r65_a_brush_entity_moved_and_one_resized() {
    let emissive = |index: usize, grown: bool| {
        let at = 1000.0 + index as f64 * 40.0;
        let far = if grown { 40.0 } else { 16.0 };
        volume(
            "emissive_volume",
            &[("_color", "1 1 1")],
            &[block([at, 0.0, 0.0], [at + 16.0, far, 16.0])],
        )
    };
    let build = |moved: f64, grown: usize| {
        let mut entities = vec![
            ws(&[]),
            door(
                &[],
                &[
                    cube([moved, 0.0, 0.0], 16.0),
                    cube([moved + 16.0, 0.0, 0.0], 16.0),
                ],
            ),
        ];
        entities.extend((0..256).map(|index| emissive(index, index == grown)));
        map(&entities)
    };
    assert_eq!(
        diff(&build(0.0, usize::MAX), &build(64.0, 7)),
        [
            "~ func_door[0,0,0..32,16,16] -> func_door[64,0,0..96,16,16]: moved",
            "~ brush[0,0,0..16,16,16] -> brush[64,0,0..80,16,16]: moved",
            "~ brush[16,0,0..32,16,16] -> brush[80,0,0..96,16,16]: moved",
            "~ emissive_volume[1280,0,0..1296,16,16] -> emissive_volume[1280,0,0..1296,40,16]: reshaped",
            "- brush[1280,0,0..1296,16,16]",
            "+ brush[1280,0,0..1296,40,16]",
        ]
    );
}

#[test]
fn pin_r66_co_located_twins_with_different_owners() {
    let trigger = |mode: &str| {
        volume(
            "trigger_volume",
            &[("fire_mode", mode)],
            &[cube([0.0; 3], 16.0)],
        )
    };
    let a = map(&[ws(&[]), trigger("once"), trigger("multiple")]);
    let b1 = map(&[ws(&[]), trigger("multiple"), trigger("once")]);
    assert!(diff(&a, &b1).is_empty());
    let b2 = map(&[ws(&[]), trigger("once")]);
    assert_eq!(
        diff(&a, &b2),
        [
            "- trigger_volume[0,0,0..16,16,16]~2",
            "- brush[0,0,0..16,16,16]~2"
        ]
    );
}

#[test]
fn pin_r67_a_label_handed_over_and_swapped() {
    let a = map(&[
        ws(&[]),
        light([0.0; 3], &[("label", "lamp"), ("_color", "1 0 0")]),
        light([50.0, 0.0, 0.0], &[("_color", "0 1 0")]),
    ]);
    let b = map(&[
        ws(&[]),
        light([0.0; 3], &[("_color", "1 0 0")]),
        light([50.0, 0.0, 0.0], &[("label", "lamp"), ("_color", "0 1 0")]),
    ]);
    assert_eq!(
        diff(&a, &b),
        [
            "~ label:lamp -> light@0,0,0: keys[label]",
            "~ light@50,0,0 -> label:lamp: keys[label]"
        ]
    );
    let swapped_a = map(&[
        ws(&[]),
        light([0.0; 3], &[("label", "a")]),
        light([50.0, 0.0, 0.0], &[("label", "b")]),
    ]);
    let swapped_b = map(&[
        ws(&[]),
        light([0.0; 3], &[("label", "b")]),
        light([50.0, 0.0, 0.0], &[("label", "a")]),
    ]);
    assert_eq!(
        diff(&swapped_a, &swapped_b),
        [
            "~ label:a -> label:b: keys[label]",
            "~ label:b -> label:a: keys[label]"
        ]
    );
    let doors_a = map(&[
        ws(&[]),
        door(&[("name", "x")], &[cube([0.0; 3], 16.0)]),
        door(&[("name", "y")], &[cube([50.0, 0.0, 0.0], 16.0)]),
    ]);
    let doors_b = map(&[
        ws(&[]),
        door(&[("name", "y")], &[cube([0.0; 3], 16.0)]),
        door(&[("name", "x")], &[cube([50.0, 0.0, 0.0], 16.0)]),
    ]);
    assert_eq!(
        diff(&doors_a, &doors_b),
        [
            "~ name:x -> name:y: keys[name]",
            "~ name:y -> name:x: keys[name]"
        ]
    );
}

#[test]
fn pin_r68_identical_objects_moved_together() {
    let build = |lights: f64, stairs: f64| {
        let mut world = Vec::new();
        for step in 0..5 {
            world.push(cube(
                [stairs + step as f64 * 16.0, 200.0, step as f64 * 8.0],
                16.0,
            ));
        }
        map(&[
            ws(&world),
            group("9", "pair", &[], &[]),
            light([lights, 0.0, 0.0], &[("_tb_group", "9")]),
            light([lights + 30.0, 0.0, 0.0], &[("_tb_group", "9")]),
        ])
    };
    let moved = diff(&build(0.0, 0.0), &build(500.0, 1000.0));
    assert_eq!(moved.len(), 7, "{moved:?}");
    assert!(
        moved.iter().all(|line| line.ends_with(": moved")),
        "{moved:?}"
    );
    assert_eq!(
        sorted(diff(&build(500.0, 1000.0), &build(0.0, 0.0))).len(),
        7
    );

    let runs = |first: f64, second: f64, grouped: bool| {
        let run = |at: f64| -> Vec<String> {
            (0..3)
                .map(|step| cube([at + step as f64 * 16.0, 0.0, 0.0], 16.0))
                .collect()
        };
        if grouped {
            map(&[
                ws(&[]),
                group("1", "a", &[], &run(first)),
                group("2", "b", &[], &run(1000.0 + second)),
            ])
        } else {
            map(&[ws(&[run(first), run(1000.0 + second)].concat())])
        }
    };
    let apart = diff(&runs(0.0, 0.0, false), &runs(300.0, 500.0, false));
    assert_eq!(
        apart.iter().filter(|line| line.starts_with("- ")).count(),
        6,
        "{apart:?}"
    );
    assert_eq!(
        apart.iter().filter(|line| line.starts_with("+ ")).count(),
        6
    );
    let grouped = diff(&runs(0.0, 0.0, true), &runs(300.0, 500.0, true));
    assert_eq!(grouped.len(), 6);
    assert!(
        grouped.iter().all(|line| line.ends_with(": moved")),
        "{grouped:?}"
    );
}

#[test]
fn pin_r70_a_descriptor_lost_without_an_edit_to_its_object() {
    let a = map(&[
        ws(&[]),
        door(&[("name", "door_east")], &[cube([0.0; 3], 16.0)]),
    ]);
    let b = map(&[
        ws(&[]),
        door(&[("name", "door_east")], &[cube([0.0; 3], 16.0)]),
        door(&[("name", "door_east")], &[cube([100.0, 0.0, 0.0], 16.0)]),
    ]);
    assert_eq!(
        diff(&a, &b),
        [
            "~ name:door_east -> func_door[0,0,0..16,16,16]: readdressed",
            "+ func_door[100,0,0..116,16,16]",
            "+ brush[100,0,0..116,16,16]",
        ]
    );
}

#[test]
fn pin_r71_tied_objects_changed_differently() {
    let a = map(&[ws(&[]), light([5.0; 3], &[]), light([5.0; 3], &[])]);
    let b = map(&[
        ws(&[]),
        light([5.0; 3], &[("_color", "0 255 0")]),
        light([5.0; 3], &[("_color", "0 0 255")]),
    ]);
    let changed = diff(&a, &b);
    assert_eq!(
        changed.iter().filter(|line| line.starts_with("- ")).count(),
        2,
        "{changed:?}"
    );
    assert_eq!(
        changed.iter().filter(|line| line.starts_with("+ ")).count(),
        2
    );
    let c = map(&[ws(&[]), light([5.0; 3], &[("_color", "1 1 1")])]);
    let replaced = diff(&a, &c);
    assert_eq!(
        replaced,
        ["- light@5,5,5~1", "- light@5,5,5~2", "+ light@5,5,5"]
    );
}

#[test]
fn pin_r72_a_labelled_entity_beside_a_newcomer_at_its_old_place() {
    let a = map(&[
        ws(&[]),
        light([0.0; 3], &[("label", "lamp"), ("_color", "255 0 0")]),
    ]);
    let b = map(&[
        ws(&[]),
        light(
            [80.0, 0.0, 0.0],
            &[("label", "lamp"), ("_color", "0 255 0")],
        ),
        light([0.0; 3], &[("_color", "0 0 255")]),
    ]);
    assert_eq!(
        diff(&a, &b),
        [
            "~ label:lamp -> label:lamp: keys[_color], moved",
            "+ light@0,0,0"
        ]
    );
}

#[test]
fn pin_r74_a_repeated_name_is_not_an_identity() {
    let named = |at: f64, colour: &str| {
        light(
            [at, 0.0, 0.0],
            &[("name", "hall_lights"), ("_color", colour)],
        )
    };
    let a = map(&[
        ws(&[]),
        named(0.0, "1 0 0"),
        named(10.0, "0 1 0"),
        named(20.0, "0 0 1"),
    ]);
    let b = map(&[
        ws(&[]),
        named(0.0, "1 0 0"),
        named(20.0, "0 0 1"),
        named(90.0, "1 1 0"),
    ]);
    assert_eq!(diff(&a, &b), ["- light@10,0,0", "+ light@90,0,0"]);
}

#[test]
fn pin_r75_a_volume_deleted_and_another_drawn() {
    let fog = |brush: String| volume("fog_volume", &[("density", "0.2")], &[brush]);
    let v1 = || fog(cube([0.0; 3], 32.0));
    let v2 = || fog(cube([100.0, 0.0, 0.0], 32.0));
    let a = map(&[ws(&[]), v1(), v2()]);
    let v3 = fog(block([300.0, 0.0, 0.0], [340.0, 20.0, 32.0]));
    let b = map(&[ws(&[]), v2(), v3]);
    assert_eq!(
        diff(&a, &b),
        [
            "- fog_volume[0,0,0..32,32,32]",
            "- brush[0,0,0..32,32,32]",
            "+ fog_volume[300,0,0..340,20,32]",
            "+ brush[300,0,0..340,20,32]",
        ]
    );
    let dragged = map(&[
        ws(&[]),
        fog(block([0.0; 3], [32.0, 48.0, 32.0])),
        fog(block([100.0, 0.0, 0.0], [140.0, 32.0, 32.0])),
    ]);
    let changed = diff(&a, &dragged);
    assert_eq!(
        changed
            .iter()
            .filter(|line| line.ends_with(": reshaped"))
            .count(),
        2,
        "{changed:?}"
    );
}

#[test]
fn pin_r80_a_class_changed() {
    let a = map(&[
        ws(&[]),
        light([0.0; 3], &[("label", "lamp")]),
        light([50.0, 0.0, 0.0], &[]),
        volume(
            "kinematic_mover",
            &[("name", "lift")],
            &[cube([100.0, 0.0, 0.0], 16.0)],
        ),
        light([200.0, 0.0, 0.0], &[("label", "beacon")]),
    ]);
    let b = map(&[
        ws(&[]),
        volume("light_spot", &[("origin", "0 0 0"), ("label", "lamp")], &[]),
        volume("light_spot", &[("origin", "50 0 0")], &[]),
        volume(
            "trigger_volume",
            &[("name", "lift")],
            &[cube([100.0, 0.0, 0.0], 16.0)],
        ),
        volume(
            "light_area",
            &[("label", "beacon")],
            &[cube([200.0, 0.0, 0.0], 16.0)],
        ),
    ]);
    assert_eq!(
        diff(&a, &b),
        [
            "~ label:lamp -> label:lamp: keys[classname]",
            "~ name:lift -> name:lift: keys[classname]",
            "- light@50,0,0",
            "- label:beacon",
            "+ light_spot@50,0,0",
            "+ label:beacon",
            "+ brush[200,0,0..216,16,16]",
        ]
    );
}

#[test]
fn pin_r82_identical_objects_moved_one_also_changed() {
    let build = |shift: f64, green: bool| {
        let mut entities = vec![ws(&[]), group("9", "lamps", &[], &[])];
        for index in 0..3 {
            let colour = if green && index == 1 {
                "0 255 0"
            } else {
                "255 0 0"
            };
            entities.push(light(
                [shift + index as f64 * 30.0, 0.0, 0.0],
                &[("_tb_group", "9"), ("_color", colour)],
            ));
        }
        map(&entities)
    };
    let changed = diff(&build(0.0, false), &build(500.0, true));
    assert_eq!(
        changed.iter().filter(|line| line.starts_with("- ")).count(),
        3,
        "{changed:?}"
    );
    assert_eq!(
        changed.iter().filter(|line| line.starts_with("+ ")).count(),
        3
    );
    assert!(!changed.iter().any(|line| line.contains("moved")));
}

#[test]
fn pin_r83_a_row_moved_by_its_own_spacing() {
    let row = |start: f64| {
        map(&[
            ws(&[]),
            light([start, 0.0, 0.0], &[]),
            light([start + 10.0, 0.0, 0.0], &[]),
            light([start + 20.0, 0.0, 0.0], &[]),
        ])
    };
    assert_eq!(
        diff(&row(0.0), &row(10.0)),
        ["~ light@0,0,0 -> light@30,0,0: moved"]
    );
}

#[test]
fn pin_r84_moved_and_rekeyed_unnamed() {
    let a = map(&[
        ws(&[]),
        light([0.0; 3], &[("_color", "255 0 0")]),
        volume(
            "trigger_volume",
            &[("fire_mode", "once")],
            &[cube([100.0, 0.0, 0.0], 16.0)],
        ),
    ]);
    let b = map(&[
        ws(&[]),
        light([40.0, 0.0, 0.0], &[("_color", "0 255 0")]),
        volume(
            "trigger_volume",
            &[("fire_mode", "multiple")],
            &[cube([150.0, 0.0, 0.0], 16.0)],
        ),
    ]);
    let forward = diff(&a, &b);
    assert_eq!(
        forward,
        [
            "~ brush[100,0,0..116,16,16] -> brush[150,0,0..166,16,16]: moved, owner[trigger_volume[100,0,0..116,16,16]->trigger_volume[150,0,0..166,16,16]]",
            "- light@0,0,0",
            "- trigger_volume[100,0,0..116,16,16]",
            "+ light@40,0,0",
            "+ trigger_volume[150,0,0..166,16,16]",
        ]
    );
    assert_eq!(diff(&b, &a).len(), forward.len());
}

#[test]
fn pin_r85_worldspawn_as_the_world_changes() {
    let a = map(&[ws(&[cube([0.0; 3], 64.0)])]);
    let grown = map(&[ws(&[cube([0.0; 3], 64.0), cube([500.0, 0.0, 0.0], 64.0)])]);
    let grouped = map(&[ws(&[]), group("4", "g", &[], &[cube([0.0; 3], 64.0)])]);
    for b in [&grown, &grouped] {
        assert!(
            !diff(&a, b)
                .iter()
                .any(|line| line.starts_with("~ worldspawn"))
        );
    }
    let rekeyed = map(&[ws_keys(&[("data_script", "x.ts")], &[cube([0.0; 3], 64.0)])]);
    assert_eq!(
        diff(&a, &rekeyed),
        ["~ worldspawn -> worldspawn: keys[data_script]"]
    );
}

#[test]
fn pin_r86_twins_regrouped_in_place() {
    let build = |swap: bool| {
        let (p_group, q_group) = if swap { ("10", "9") } else { ("9", "10") };
        map(&[
            ws(&[]),
            group("9", "a", &[], &[]),
            group("10", "b", &[], &[]),
            light([0.0; 3], &[("_tb_group", p_group), ("_color", "255 0 0")]),
            light(
                [50.0, 0.0, 0.0],
                &[("_tb_group", q_group), ("_color", "255 0 0")],
            ),
        ])
    };
    assert_eq!(
        diff(&build(false), &build(true)),
        [
            "~ light@0,0,0 -> light@0,0,0: container[group#9->group#10]",
            "~ light@50,0,0 -> light@50,0,0: container[group#10->group#9]",
        ]
    );
}

#[test]
fn pin_r91_a_lone_object_gains_a_twin() {
    let a = map(&[ws(&[cube([0.0; 3], 32.0)])]);
    let b = map(&[ws(&[cube([0.0; 3], 32.0), cube([0.0; 3], 32.0)])]);
    assert_eq!(diff(&a, &b), ["+ brush[0,0,0..32,32,32]~2"]);
    assert_eq!(diff(&b, &a), ["- brush[0,0,0..32,32,32]~2"]);
}

#[test]
fn pin_r92_twins_labelled_apart() {
    let a = map(&[ws(&[]), light([5.0; 3], &[]), light([5.0; 3], &[])]);
    let b = map(&[
        ws(&[]),
        light([5.0; 3], &[("label", "lamp_a")]),
        light([5.0; 3], &[("label", "lamp_b")]),
    ]);
    assert_eq!(
        diff(&a, &b),
        [
            "~ light@5,5,5~1 -> label:lamp_a: keys[label]",
            "~ light@5,5,5~2 -> label:lamp_b: keys[label]"
        ]
    );
}
