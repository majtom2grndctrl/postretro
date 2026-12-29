//! The tool's own `check` rules at their edges: the nearest maps that break
//! one and that do not.
//!
//! See: context/lib/testing_guide.md

use glam::{DMat3, DVec3};
use postretro_level_format::fog_volumes::MAX_FOG_VOLUMES;

use super::finding::Rule;
use super::tests::{
    Bench, MANIFEST, brushes, found, group, light, of, on_floor, point, scaled_first_or_last,
    sealed, untested, world,
};
use crate::map::test_maps::{cuboid, entity, plain, planes_brush};
use crate::map::verbs::edit::link_fixture::{about, mirror, quarter, rooms};
use crate::map::verbs::edit::linked_inner_tests::turned_far;
use crate::map::verbs::edit::moves_tests::write_png;

fn rules(text: &str) -> Vec<Rule> {
    let found = found(text, &(vec![], sealed));
    found.into_iter().map(|(rule, ..)| rule).collect()
}

#[test]
fn a_healthy_map_has_no_finding() {
    let spawner = |origin, count| {
        // Names are not looked up, and none is a spawner turned off.
        let keys = [("archetype", "no_such_enemy"), ("count", count)];
        point("entity_spawner", origin, &keys)
    };
    let mut entities = vec![
        spawner("32 32 32", "0"),
        spawner("64 32 32", "3"),
        point("player_spawn", "96 32 32", &[("angle", "90")]),
        // A blank value reads as an absent key.
        light("128 32 32", &[("style", ""), ("_tags", "lamps hall")]),
        // Flush with the floor, and just outside a brush.
        light("160 32 0", &[]),
        light("192 32 -16.5", &[]),
        point("light_sun", "224 32 -8", &[("light", "100")]),
        point(
            "light_dynamic",
            "256 32 32",
            &[
                ("light", "9"),
                ("_falloff_range", "99"),
                ("carrier", "lift"),
            ],
        ),
        brushes(
            "kinematic_mover",
            &[("name", "lift"), ("path", "up")],
            plain([256.0, 0.0, 0.0], [288.0, 64.0, 16.0]),
        ),
        point("kinematic_waypoint", "272 32 64", &[("name", "up")]),
        // No face of a trigger is drawn.
        brushes(
            "trigger_volume",
            &[("target_tag", "hall"), ("command", "enable")],
            plain([0.0; 3], [32.0; 3]).replace("wall", "lost"),
        ),
        // The compiler reads all of these as `trim/cap`.
        brushes(
            "func_group",
            &[],
            cuboid(
                [320.0, 0.0, 0.0],
                [352.0; 3],
                [
                    "trim/cap",
                    "TRIM/Cap",
                    "textures/trim/cap",
                    "trim\\cap",
                    "wall",
                    "wall",
                ],
            ),
        ),
    ];
    entities.extend((0..MAX_FOG_VOLUMES).map(|at| {
        let origin = format!("{} 400 32", 8 * at);
        point("fog_lamp", &origin, &[])
    }));
    let found = found(&on_floor(&entities), &(vec![], sealed));
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn a_key_the_engine_needs_is_an_error_absent_or_blank() {
    let at = "32 32 32";
    for (class, keys, message) in [
        (
            "entity_spawner",
            &[("archetype", "grunt")][..],
            "`count` is absent",
        ),
        (
            "entity_spawner",
            &[("archetype", "grunt"), ("count", " ")],
            "`count` is blank",
        ),
        (
            "entity_spawner",
            &[("archetype", ""), ("count", "2")],
            "`archetype` is blank",
        ),
        ("prop_mesh", &[], "`model` is absent"),
        ("projectile_trap", &[], "`weapon` is absent"),
        (
            "player_spawn",
            &[("entity_class", " ")],
            "`entity_class` is blank",
        ),
    ] {
        let found = found(&on_floor(&[point(class, at, keys)]), &(vec![], sealed));
        let [(Rule::NeededKey, objects, got)] = &found[..] else {
            panic!("{class} {keys:?}: {found:#?}");
        };
        assert_eq!(objects, &[format!("{class}@32,32,32")]);
        assert!(got.starts_with(message), "{got}");
    }
}

#[test]
fn a_missing_texture_counts_only_where_the_build_draws_it() {
    let lost = || plain([64.0; 3], [128.0; 3]).replace("wall", "lost");
    for (class, drawn) in [
        ("func_group", true),
        ("light_area", true),
        ("switch", true),
        ("kinematic_mover", true),
        ("fluid_volume", true),
        ("trigger_volume", false),
        ("fog_volume", false),
        ("map_region", false),
        ("gremlin", false),
    ] {
        let rules = rules(&on_floor(&[brushes(class, &[], lost())]));
        assert_eq!(rules.contains(&Rule::MissingTexture), drawn, "{class}");
    }

    // One face of six is named as the face.
    let one = cuboid(
        [64.0; 3],
        [128.0; 3],
        ["wall", "wall", "wall", "lost", "wall", "wall"],
    );
    let found = found(&world(&[one], &[]), &(vec![], sealed));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].1, ["brush[64,64,64..128,128,128]:+z"]);
}

#[test]
fn a_map_outside_a_content_tree_gets_one_finding_for_its_textures() {
    let bench = Bench::new(&on_floor(&[]));
    std::fs::remove_dir_all(bench.root.path().join("textures")).expect("removes");
    let found = of(bench.check(&(vec![], sealed)));
    let [(Rule::MissingTexture, objects, message)] = &found[..] else {
        panic!("{found:#?}");
    };
    assert!(
        objects.is_empty() && message.contains("does not exist"),
        "{message}"
    );

    let bench = Bench::new(&on_floor(&[]));
    bench.write("textures/kit/wall.png", "no picture");
    let found = of(bench.check(&(vec![], sealed)));
    let [(Rule::MissingTexture, _, message)] = &found[..] else {
        panic!("{found:#?}");
    };
    assert!(message.contains("cannot be read as a PNG"), "{message}");
}

/// The build reads one folder under `textures/`, no more and no fewer, and
/// the names TrenchBroom hides as well.
#[test]
fn a_texture_is_missing_where_the_build_does_not_find_it() {
    let of_texture = |texture: &str| {
        let brush = plain([64.0; 3], [128.0; 3]).replace("wall", texture);
        let bench = Bench::new(&world(&[brush], &[]));
        for file in ["bare", "trim/deep/low", "trim/cap_n"] {
            let file = bench.root.path().join(format!("textures/{file}.png"));
            write_png(&file, 64, 64);
        }
        of(bench.check(&(vec![], sealed)))
    };
    for lost in ["bare", "textures/bare", "trim/deep/low", "TRIM/deep/low"] {
        let found = of_texture(lost);
        let [(Rule::MissingTexture, _, message)] = &found[..] else {
            panic!("{lost}: {found:#?}");
        };
        assert!(message.contains("one folder deep; move "), "{message}");
    }
    assert_eq!(of_texture("trim/cap_n"), []);
    // A name offered in its place is one a face can use.
    let found = of_texture("trim/cap_m");
    assert!(found[0].2.contains("did you mean `trim/cap`"), "{found:#?}");
    assert!(!found[0].2.contains("cap_n"), "{found:#?}");
}

/// A map may hold a number the build reads and no edit would write.
#[test]
fn a_value_the_build_reads_is_no_error() {
    let lamp = [
        ("light", "300.0"),
        ("_falloff_range", " 512.0"),
        ("_color", "+255 0 0"),
    ];
    let mover = |poses| {
        let keys = [("name", "lift"), ("light_poses", poses)];
        brushes("kinematic_mover", &keys, plain([0.0; 3], [32.0; 3]))
    };
    let spawner = |count| {
        let keys = [("archetype", "grunt"), ("count", count)];
        point("entity_spawner", "32 32 32", &keys)
    };
    let fine = [
        point("light", "64 32 32", &lamp),
        mover(" 4"),
        spawner("+2"),
    ];
    assert_eq!(rules(&on_floor(&fine)), []);
    for wrong in [
        // These readers take no decimal, and the engine's no space.
        mover("4.0"),
        spawner("2.0"),
        spawner(" 2"),
        spawner("-2"),
        light("64 32 32", &[("style", "1.5")]),
        light("64 32 32", &[("_color", "256 0 0")]),
    ] {
        assert_eq!(
            rules(&on_floor(std::slice::from_ref(&wrong))),
            [Rule::Value],
            "{wrong}"
        );
    }
}

/// A command reaches movers by tag, and a mover finds its path by name.
#[test]
fn a_name_where_a_key_reads_tags_reaches_nothing() {
    let trigger = |tag| {
        let keys = [("target_tag", tag), ("command", "start")];
        brushes("trigger_volume", &keys, plain([0.0; 3], [32.0; 3]))
    };
    let mover = |path| {
        let keys = [("name", "lift"), ("_tags", "elev"), ("path", path)];
        brushes("kinematic_mover", &keys, plain([64.0; 3], [96.0; 3]))
    };
    let stop = |keys: &[(&str, &str)]| point("kinematic_waypoint", "80 80 80", keys);
    let map = |tag, path| {
        let stop = stop(&[("name", "top"), ("_tags", "stops")]);
        found(
            &on_floor(&[trigger(tag), mover(path), stop]),
            &(vec![], sealed),
        )
    };
    assert_eq!(
        map("elev", "top")
            .iter()
            .filter(|(rule, ..)| *rule == Rule::DanglingReference)
            .count(),
        0
    );
    for (tag, path, mend) in [
        ("lift", "top", "add it to that one's `_tags`"),
        ("elev", "stops", "set its `name`"),
        // Never a name that would not reach it either.
        ("lfit", "top", "name the object it should reach"),
        ("elv", "top", "did you mean `elev`"),
    ] {
        let found = map(tag, path);
        let dangling = found
            .iter()
            .find(|(rule, ..)| *rule == Rule::DanglingReference);
        let (.., message) = dangling.unwrap_or_else(|| panic!("{tag} {path}: {found:#?}"));
        assert!(message.contains(mend), "{message}");
    }
}

/// A `checkpoint` no seam has as its `name` is one a script saves.
#[test]
fn a_checkpoint_no_seam_has_is_no_finding() {
    let spawn = point("player_spawn", "96 96 32", &[("checkpoint", "boss_door")]);
    assert_eq!(rules(&on_floor(&[spawn])), []);
}

/// A prefetch region finds its seam by the seam's `name`.
#[test]
fn a_prefetch_region_naming_a_seam_the_map_lacks_dangles() {
    let map = |named| {
        let seam = brushes(
            "level_seam",
            &[("name", "airlock"), ("target", "next")],
            plain([64.0; 3], [96.0; 3]),
        );
        let region = brushes(
            "level_seam_prefetch",
            &[("seam", named)],
            plain([0.0; 3], [32.0; 3]),
        );
        found(&on_floor(&[seam, region]), &(vec![], sealed))
    };
    let dangling = |found: &[(Rule, Vec<String>, String)]| {
        found
            .iter()
            .filter(|(rule, ..)| *rule == Rule::DanglingReference)
            .map(|(.., message)| message.clone())
            .collect::<Vec<_>>()
    };
    let right = map("airlock");
    assert!(dangling(&right).is_empty(), "{right:#?}");
    let typo = map("airlok");
    let messages = dangling(&typo);
    let [message] = messages.as_slice() else {
        panic!("one dangling reference: {typo:#?}");
    };
    assert!(message.contains("`seam` names `airlok`"), "{message}");
    assert!(message.contains("did you mean `airlock`"), "{message}");
}

/// The build makes no fog of either, so neither takes a place under the cap.
#[test]
fn fog_with_no_shape_counts_against_no_cap() {
    let mut entities: Vec<String> = (0..MAX_FOG_VOLUMES)
        .map(|at| point("fog_lamp", &format!("{} 32 32", 8 * at), &[]))
        .collect();
    entities.push(point("fog_volume", "32 64 32", &[]));
    entities.push(brushes("fog_lamp", &[], plain([0.0; 3], [32.0; 3])));
    assert!(!rules(&on_floor(&entities)).contains(&Rule::FogCap));
}

#[test]
fn a_buried_light_says_what_it_does_there() {
    let keys = [("light", "200"), ("_falloff_range", "256")];
    for (class, effect) in [
        ("light", "it lights nothing"),
        ("light_dynamic", "it shines through the brush"),
    ] {
        let found = found(
            &on_floor(&[point(class, "32 32 -8", &keys)]),
            &(vec![], sealed),
        );
        let [(Rule::BuriedLight, _, message)] = &found[..] else {
            panic!("{class}: {found:#?}");
        };
        assert!(message.contains(effect), "{message}");
    }
}

/// A group of brushes alone has no entity to take the key.
#[test]
fn a_key_brushwork_keeps_goes_on_an_entity_made_of_it() {
    let hall = |key| group("3", "hall", &[(key, "always")]);
    let brushless = entity(
        1,
        &[
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_name", "hall"),
            ("_tb_id", "3"),
            ("_reflection_capture", "always"),
        ],
        &[],
    );
    for (key, group, mend) in [
        (
            "_reflection_capture",
            hall("_reflection_capture"),
            "`add <map> func_group",
        ),
        ("speed", hall("speed"), "put it on the entities inside"),
        ("label", hall("label"), "`group:<name>`"),
        (
            "_reflection_capture",
            brushless,
            "put it on the entities inside",
        ),
    ] {
        let lamp = light("64 32 32", &[("_tb_group", "3")]);
        let found = found(&on_floor(&[group, lamp]), &(vec![], sealed));
        let [(Rule::DroppedKey, _, message)] = &found[..] else {
            panic!("{key}: {found:#?}");
        };
        assert!(message.contains(mend), "{message}");
    }
}

#[test]
fn a_spare_plane_leaves_a_brush_solid() {
    let cube = [
        ([1.0, 0.0, 0.0], [128.0; 3]),
        ([0.0, 1.0, 0.0], [128.0; 3]),
        ([0.0, 0.0, 1.0], [128.0; 3]),
        ([-1.0, 0.0, 0.0], [64.0; 3]),
        ([0.0, -1.0, 0.0], [64.0; 3]),
        ([0.0, 0.0, -1.0], [64.0; 3]),
    ];
    let spare = [&cube[..], &[([1.0, 0.0, 0.0], [512.0; 3])]].concat();
    assert_eq!(rules(&world(&[planes_brush(&spare, "wall")], &[])), []);

    // The box turned inside out encloses nothing.
    let inverted = cube.map(|(normal, on)| (normal.map(|value: f64| -value), on));
    assert_eq!(
        rules(&world(&[planes_brush(&inverted, "wall")], &[])),
        [Rule::NotSolid]
    );
}

#[test]
fn true_copies_give_no_finding_and_are_counted() {
    let textured = |x: f64| {
        cuboid(
            [x, 0.0, 0.0],
            [x + 64.0, 32.0, 16.0],
            ["kit/a", "kit/b", "kit/c", "kit/a", "kit/c", "kit/b"],
        )
    };
    let eighth = about(
        DMat3::from_rotation_z(45f64.to_radians()),
        DVec3::new(-408.0, -408.0, 0.0),
    );
    let copies = rooms(&[textured(0.0)], &[], &[quarter(), mirror(), eighth], &[]);
    for text in [copies, turned_far()] {
        // Not every fixture holds an entity to test from.
        let bench = Bench::new(&text);
        let checked = bench.check(&(vec![], untested));
        let groups = text.matches("_tb_linked_group_id").count();
        let summary = &checked.summaries[0];
        assert_eq!((summary.linked_groups, summary.links), (groups, 1));
        let map = bench.root.path().join("maps/map.map").into_os_string();
        let listed = crate::map::execute(vec!["ls".into(), map]).stdout;
        assert_eq!(listed.matches("linked: yes").count(), groups, "{listed}");
        let printed = checked.to_text();
        let counted = format!("; {groups} linked groups on 1 link\n");
        assert!(printed.contains(&counted), "{printed}");
        let found = of(checked);
        assert!(
            matches!(&found[..], [(Rule::LeaksUntested, ..)]),
            "{found:#?}"
        );
    }
}

#[test]
fn a_copy_a_point_moved_in_has_changed() {
    let moved = turned_far().replacen("( 0 0 0 ) ( 0 1 0 )", "( 0.125 0 0 ) ( 0 1 0 )", 1);
    assert_ne!(moved, turned_far());
    assert_eq!(rules(&moved), [Rule::ChangedCopy]);
}

/// Where TrenchBroom puts an undeclared class in a turned copy is unknown,
/// which is no difference: the class is what to mend. A real one beside it
/// still shows, and names that copy alone.
#[test]
fn an_undeclared_class_is_no_change_in_a_turned_copy() {
    let text = rooms(
        &[plain([0.0; 3], [64.0, 32.0, 16.0])],
        &[("player_spawn", "16 8 40")],
        &[quarter(), mirror()],
        &[],
    )
    .replace("player_spawn", "mod_thing");
    assert_eq!(rules(&text), [Rule::UnknownClass]);
    let kept = text.rfind("mod_thing").expect("the last copy's");
    let (head, tail) = text.split_at(kept);
    let changed = format!("{head}{}", tail.replacen("mod_thing", "mod_other", 1));
    let found = found(&changed, &(vec![], sealed));
    let copies: Vec<_> = found
        .iter()
        .filter(|(rule, ..)| *rule == Rule::ChangedCopy)
        .flat_map(|(_, objects, _)| objects)
        .collect();
    assert_eq!(copies, ["group#3"], "{found:#?}");
}

#[test]
fn a_scaled_copy_is_named_whichever_comes_first() {
    let found = found(&scaled_first_or_last(true), &(vec![], sealed));
    let [(Rule::ScaledCopy, objects, _)] = &found[..] else {
        panic!("{found:#?}");
    };
    assert_eq!(objects, &["group#1"]);
}

/// A door grouped by itself inside the hall's group is not the hall's lamps'
/// to ride.
#[test]
fn lamps_beside_a_door_in_its_own_group_give_no_finding() {
    let lamp = |origin| {
        let keys = [
            ("light", "200"),
            ("_falloff_range", "256"),
            ("_tb_group", "1"),
        ];
        point("light_dynamic", origin, &keys)
    };
    let text = on_floor(&[
        group("1", "hall", &[]),
        group("2", "door", &[("_tb_group", "1")]),
        lamp("200 200 32"),
        lamp("232 200 32"),
        brushes(
            "kinematic_mover",
            &[("name", "door"), ("path", "open"), ("_tb_group", "2")],
            plain([256.0, 0.0, 0.0], [288.0, 64.0, 64.0]),
        ),
        point("kinematic_waypoint", "272 32 96", &[("name", "open")]),
    ]);
    assert_eq!(rules(&text), []);
}

#[test]
fn a_light_a_mover_carries_may_start_inside_the_wall() {
    let lift = brushes(
        "kinematic_mover",
        &[("name", "lift"), ("path", "up")],
        plain([256.0, 0.0, -8.0], [288.0, 64.0, 16.0]),
    );
    let up = point("kinematic_waypoint", "272 32 64", &[("name", "up")]);
    let lamp = |keys: &[(&str, &str)]| {
        let mut all = vec![("light", "9"), ("_falloff_range", "99")];
        all.extend_from_slice(keys);
        point("light_dynamic", "272 32 -8", &all)
    };
    let carried = on_floor(&[lift.clone(), up.clone(), lamp(&[("carrier", "lift")])]);
    assert_eq!(rules(&carried), []);
    assert_eq!(
        rules(&on_floor(&[lift, up, lamp(&[])])),
        [Rule::BuriedLight]
    );
}

#[test]
fn a_reference_counts_names_tags_and_what_a_command_asks() {
    let trigger = |keys: &[(&str, &str)]| {
        let text = on_floor(&[
            brushes("trigger_volume", keys, plain([0.0; 3], [32.0; 3])),
            light("32 32 32", &[("_tags", "lamps hall")]),
            point("kinematic_waypoint", "64 64 64", &[("name", "stop_b")]),
        ]);
        rules(&text)
    };
    assert_eq!(trigger(&[("target_tag", "hall")]), []);
    assert_eq!(trigger(&[("target_tag", " ")]), []);
    assert_eq!(trigger(&[("target_tag", "hal")]), [Rule::DanglingReference]);
    // A reaction's name is a script's, and most commands' argument is no name.
    assert_eq!(trigger(&[("on_fire", "openDoor")]), []);
    let go = |arg| trigger(&[("command", "go_to_path_node"), ("command_arg", arg)]);
    assert_eq!(go("stop_b"), []);
    assert_eq!(go("stop_c"), [Rule::DanglingReference]);
    assert_eq!(
        trigger(&[("command", "3"), ("command_arg", "stop_c")]),
        [Rule::DanglingReference]
    );
}

#[test]
fn a_projects_own_classes_are_known() {
    let bench = Bench::new(&on_floor(&[
        point("gremlin", "32 32 32", &[("mood", "sour"), ("lair", "den")]),
        point("gremlin", "64 32 32", &[("mod", "sour")]),
    ]));
    bench.write("postretro.toml", MANIFEST);
    bench.write(
        "game.fgd",
        "@PointClass = gremlin : \"Gremlin\" [\n mood(string) : \"Mood\"\n \
         lair(target_destination) : \"Lair\"\n]\n",
    );
    let found = of(bench.check(&(vec![], sealed)));
    let [(first, _, key), (second, _, reference)] = &found[..] else {
        panic!("{found:#?}");
    };
    assert_eq!(
        (*first, *second),
        (Rule::UnknownKey, Rule::DanglingReference)
    );
    assert!(key.contains("did you mean `mood`"), "{key}");
    assert!(reference.contains("`lair` names `den`"), "{reference}");
}
