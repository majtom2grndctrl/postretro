//! The rename and drop guard over copies of a group, where a name reaches
//! what is closest to it.
//!
//! See: context/lib/testing_guide.md

use super::clone_tests::ok;
use super::linked_inner_tests;
use super::tests::{Bench, assert_refused_unchanged, changed_lines};
use crate::map::output::Output;
use crate::map::test_maps::{entity, map, plain, worldspawn};

pub(super) type Keys<'a> = &'a [(&'a str, &'a str)];

/// A group and the entities each says it is in.
pub(super) fn group(id: &str, name: &str) -> String {
    let keys = [
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", name),
        ("_tb_id", id),
    ];
    entity(0, &keys, &[])
}

/// An entity named by its `label` alone, in group `id` unless that is empty:
/// a point, or one brush at `x`.
pub(super) fn held(
    class: &str,
    label: &str,
    id: &str,
    x: f64,
    solid: bool,
    keys: Keys<'_>,
) -> String {
    let origin = format!("{x} 8 8");
    let mut all = vec![("classname", class), ("label", label)];
    if !solid {
        all.push(("origin", &origin));
    }
    all.extend_from_slice(keys);
    if !id.is_empty() {
        all.push(("_tb_group", id));
    }
    let brushes = solid.then(|| plain([x, 0.0, 64.0], [x + 16.0, 16.0, 80.0]));
    entity(0, &all, brushes.as_slice())
}

/// A door whose path goes from `open` to `shut`, its labels ending in `id`.
pub(super) fn door(id: &str, x: f64) -> Vec<String> {
    let named = |what: &str| format!("{what}{id}");
    vec![
        held(
            "kinematic_mover",
            &named("leaf"),
            id,
            x,
            true,
            &[("path", "open")],
        ),
        held(
            "kinematic_waypoint",
            &named("open"),
            id,
            x,
            false,
            &[("name", "open"), ("next", "shut")],
        ),
        held(
            "kinematic_waypoint",
            &named("shut"),
            id,
            x + 8.0,
            false,
            &[("name", "shut")],
        ),
    ]
}

pub(super) fn bench(entities: &[String]) -> Bench {
    let mut all = vec![worldspawn(&[])];
    all.extend_from_slice(entities);
    Bench::new(&map(&all))
}

/// Two plain copies of a door group.
pub(super) fn two_doors() -> Bench {
    let mut all = vec![group("1", "door")];
    all.extend(door("1", 0.0));
    all.push(group("2", "door"));
    all.extend(door("2", 256.0));
    bench(&all)
}

/// Run and require a refusal that says each of `says` and nothing of `not`.
#[track_caller]
fn refuses(bench: &Bench, verb: &str, args: &[&str], says: &[&str], not: &[&str]) {
    let before = bench.text();
    let output = match verb {
        "apply" => bench.apply(args[0], &args[1..]),
        _ => bench.run(verb, args),
    };
    assert_refused_unchanged(bench, &before, &output, says);
    says_nothing_of(&output, not);
}

#[track_caller]
fn says_nothing_of(output: &Output, not: &[&str]) {
    for text in not {
        assert!(!output.stderr.contains(text), "`{text}`: {}", output.stderr);
    }
}

#[test]
fn a_rename_in_one_copy_refuses_over_that_copys_reference() {
    let bench = two_doors();
    refuses(
        &bench,
        "set",
        &["label:open2", "name=ajar"],
        &[
            "renaming `open` to `ajar` on label:open2",
            "label:leaf2: path = open; it now finds label:open1",
            "--with-refs",
        ],
        &["leaf1"],
    );
    refuses(
        &bench,
        "remove",
        &["label:open2"],
        &[
            "label:open2 no longer carries `open`",
            "label:leaf2: path = open",
        ],
        &["leaf1"],
    );
    refuses(
        &bench,
        "unset",
        &["label:shut1", "name"],
        &["label:open1: next = shut"],
        &["open2"],
    );

    // The same of a copy a recipe makes.
    let mut one = vec![group("1", "door")];
    one.extend(door("1", 0.0));
    let bench = self::bench(&one);
    let recipe = "new = clone group:door --by 256,0,0\nset @new/name:open name=ajar";
    refuses(
        &bench,
        "apply",
        &[recipe],
        &["line 2: renaming `open` to `ajar`", ": path = open"],
        &["label:leaf1: path"],
    );
    let before = bench.text();
    ok(&bench.apply(&format!("{recipe} --with-refs"), &[]));
    let after = bench.text();
    assert!(after.starts_with(before.trim_end()), "{after}");
    let added = &after[before.trim_end().len()..];
    assert!(added.contains("\"path\" \"ajar\""), "{added}");
    assert!(added.contains("\"name\" \"ajar\""), "{added}");
}

#[test]
fn with_refs_rewrites_only_what_reached_it() {
    let bench = two_doors();
    let before = bench.text();
    ok(&bench.run("set", &["label:open2", "name=ajar", "--with-refs"]));
    let changed = |old: &str, new: &str| (old.to_string(), new.to_string());
    assert_eq!(
        changed_lines(&before, &bench.text()),
        [
            changed("\"path\" \"open\"", "\"path\" \"ajar\""),
            changed("\"name\" \"open\"", "\"name\" \"ajar\""),
        ]
    );
    // The copies are apart: each keeps its own.
    let after = bench.text();
    let first = after.split("label\" \"leaf2").next().expect("a half");
    assert!(first.contains("\"path\" \"open\""), "{after}");
}

/// A node a command names goes with its waypoint, on the one mover its tag
/// reaches; on two it cannot follow one of them.
#[test]
fn a_command_that_names_a_node_follows_its_rename() {
    let tag = [("path", "open"), ("_tags", "lift")];
    let go = [
        ("target_tag", "lift"),
        ("command", "go_to_path_node"),
        ("command_arg", "open"),
    ];
    let lift = |id: &str, x: f64| {
        let mut lift = door(id, x);
        let label = format!("leaf{id}");
        lift[0] = held("kinematic_mover", &label, id, x, true, &tag);
        lift.insert(0, group(id, "lift"));
        lift
    };
    let call = held("switch", "call", "", 512.0, true, &go);
    let one = bench(&[lift("1", 0.0), vec![call.clone()]].concat());
    refuses(
        &one,
        "set",
        &["label:open1", "name=top"],
        &["label:call: command_arg = open", "a node of label:leaf1"],
        &[],
    );
    ok(&one.run("set", &["label:open1", "name=top", "--with-refs"]));
    assert!(one.text().contains("\"command_arg\" \"top\""));
    assert!(one.text().contains("\"path\" \"top\""));

    let two = bench(&[lift("1", 0.0), lift("2", 256.0), vec![call]].concat());
    refuses(
        &two,
        "set",
        &["label:open1", "name=top", "--with-refs"],
        &["label:call: command_arg", "give it a name nothing else"],
        &[],
    );
}

#[test]
fn a_rename_refuses_only_over_a_reference_with_one_target() {
    let point = |label: &str, name: &str, x: f64| {
        held("kinematic_waypoint", label, "", x, false, &[("name", name)])
    };
    let leaf = held(
        "kinematic_mover",
        "leaf",
        "",
        0.0,
        true,
        &[("path", "open")],
    );
    for (renamed, kept) in [("a", "b"), ("b", "a")] {
        let bench = bench(&[
            leaf.clone(),
            point("a", "open", 8.0),
            point("b", "open", 64.0),
        ]);
        let output = bench.run("set", &[&format!("label:{renamed}"), "name=ajar"]);
        ok(&output);
        let reaches = format!("label:leaf: path = open now reaches label:{kept}");
        assert!(output.stdout.contains(&reaches), "{}", output.stdout);
        // Now it reaches one alone, and that one's rename refuses.
        refuses(
            &bench,
            "set",
            &[&format!("label:{kept}"), "name=wide"],
            &["label:leaf: path = open"],
            &[],
        );
    }

    let bench = bench(&[leaf, point("a", "open", 8.0), point("b", "shut", 64.0)]);
    for args in [
        &["label:b", "name=open"][..],
        &["label:b", "name=open", "--with-refs"],
    ] {
        refuses(
            &bench,
            "set",
            args,
            &[
                "naming label:b `open` takes map references from what they reached, label:a",
                "label:leaf: path = open; it now finds 2 equally close: label:a, label:b",
                "`set label:a name=<another> --with-refs`",
            ],
            &[],
        );
    }
    // The way out it names.
    ok(&bench.run("set", &["label:a", "name=wide", "--with-refs"]));
    ok(&bench.run("set", &["label:b", "name=open"]));
    assert!(bench.text().contains("\"path\" \"wide\""));
}

/// A door and the switch beside it, scoped to their group.
fn switched(id: &str, x: f64) -> Vec<String> {
    let label = |what: &str| format!("{what}{id}");
    let scoped = [("target_tag", "door"), ("target_scope", "group")];
    vec![
        group(id, "room"),
        held(
            "kinematic_mover",
            &label("leaf"),
            id,
            x,
            true,
            &[("_tags", "door")],
        ),
        held("switch", &label("switch"), id, x + 32.0, true, &scoped),
    ]
}

#[test]
fn a_scoped_switch_loses_its_door_and_refuses() {
    let rooms = [switched("1", 0.0), switched("2", 256.0)].concat();
    let bench = self::bench(&rooms);
    let rename = ["label:leaf1", "_tags=east"];
    refuses(
        &bench,
        "set",
        &rename,
        &[
            "renaming `door` to `east` on label:leaf1",
            "label:switch1: target_tag = door",
            "--with-refs",
        ],
        &["switch2"],
    );
    refuses(
        &bench,
        "remove",
        &["label:leaf1"],
        &["label:switch1: target_tag = door"],
        &["switch2"],
    );
    ok(&bench.run("set", &[&rename[..], &["--with-refs"]].concat()));
    let after = bench.text();
    let [first, second] = after.split("label\" \"leaf2").collect::<Vec<_>>()[..] else {
        panic!("two rooms: {after}");
    };
    assert!(first.contains("\"target_tag\" \"east\""), "{first}");
    assert!(second.contains("\"target_tag\" \"door\""), "{second}");

    // A second door in the group still answers.
    let spare = held(
        "kinematic_mover",
        "spare",
        "1",
        64.0,
        true,
        &[("_tags", "door")],
    );
    for (verb, args) in [("set", &rename[..]), ("remove", &["label:leaf1"])] {
        let bench = self::bench(&[rooms.clone(), vec![spare.clone()]].concat());
        ok(&bench.run(verb, args));
    }
}

#[test]
fn removing_a_whole_copy_writes() {
    let room = |id: &str, x: f64| {
        let label = |what: &str| format!("{what}{id}");
        let mut room = switched(id, x);
        let named = [
            ("mode", "seamless"),
            ("target", "far"),
            ("landmark", "mark"),
        ];
        room.push(held(
            "trigger_teleport",
            &label("gate"),
            id,
            x + 64.0,
            true,
            &named,
        ));
        room.push(held(
            "teleport_destination",
            &label("mark"),
            id,
            x,
            false,
            &[("name", "mark")],
        ));
        room
    };
    let far = held(
        "teleport_destination",
        "far",
        "",
        0.0,
        false,
        &[("name", "far")],
    );
    let bench = bench(&[room("1", 0.0), room("2", 256.0), vec![far]].concat());
    refuses(
        &bench,
        "remove",
        &["label:mark1"],
        &[
            "label:gate1: landmark = mark",
            "label:mark2, is in another copy",
        ],
        &["gate2"],
    );
    let output = bench.run("remove", &["group#1"]);
    ok(&output);
    assert!(!bench.text().contains("leaf1"));
    assert!(!output.stderr.contains("warning"), "{}", output.stderr);
}

/// The seam a spawn's `checkpoint` names; one no seam has is a script's.
#[test]
fn a_checkpoint_follows_the_seam_it_names() {
    let spawn = |label: &str, set: &str| {
        held(
            "player_spawn",
            label,
            "",
            0.0,
            false,
            &[("checkpoint", set)],
        )
    };
    let seam = held(
        "level_seam",
        "seam",
        "",
        64.0,
        true,
        &[("name", "dock"), ("target", "next")],
    );
    let bench = bench(&[spawn("arrival", "dock"), spawn("scripted", "boss"), seam]);
    refuses(
        &bench,
        "set",
        &["label:seam", "name=pier"],
        &["label:arrival: checkpoint = dock"],
        &["scripted"],
    );
    ok(&bench.run("set", &["label:seam", "name=pier", "--with-refs"]));
    assert!(bench.text().contains("\"checkpoint\" \"pier\""));
    assert!(bench.text().contains("\"checkpoint\" \"boss\""));
}

/// A prefetch region finds its seam by `name`, and no build takes it without.
#[test]
fn a_prefetch_region_follows_the_seam_it_names() {
    let solid = |class: &str, label: &str, x: f64, keys: &[(&str, &str)]| {
        held(class, label, "", x, true, keys)
    };
    let seam = [("name", "dock"), ("target", "next")];
    let bench = bench(&[
        solid("level_seam_prefetch", "region", 0.0, &[("seam", "dock")]),
        solid("level_seam", "seam", 64.0, &seam),
    ]);
    let region = ["label:region: seam = dock"];
    refuses(&bench, "set", &["label:seam", "name=pier"], &region, &[]);
    refuses(&bench, "remove", &["label:seam"], &region, &[]);
    ok(&bench.run("set", &["label:seam", "name=pier", "--with-refs"]));
    assert!(bench.text().contains("\"seam\" \"pier\""));
}

/// A key a class declares as plain text names nothing, whatever it says.
#[test]
fn a_reactions_name_is_no_reference() {
    let lever = held(
        "trigger_volume",
        "lever",
        "",
        64.0,
        true,
        &[("on_fire", "door")],
    );
    let leaf = held(
        "kinematic_mover",
        "leaf",
        "",
        0.0,
        true,
        &[("name", "door")],
    );
    let bench = bench(&[leaf, lever]);
    let output = bench.run("set", &["label:leaf", "name=gate", "--with-refs"]);
    ok(&output);
    assert!(bench.text().contains("\"on_fire\" \"door\""));
    let left = "left label:lever: on_fire = door (not a reference)";
    assert!(output.stdout.contains(left), "{}", output.stdout);
}

/// Two linked copies of a group that holds a waypoint whose `next` is `gate`,
/// the first inside a yard of its own, with `more` keys on each waypoint and
/// the gates `gates` says, each its label and group.
pub(super) fn linked_stops(more: Keys<'_>, gates: &[(&str, &str)]) -> String {
    let stop = |label: &str, id: &str, x: f64| {
        let keys = [&[("name", label), ("next", "gate")], more].concat();
        held("kinematic_waypoint", label, id, x, false, &keys)
    };
    let leaf = |id: &str, parent: Option<&str>, x: f64| {
        linked_inner_tests::group(id, "leaf", "leaf", parent, x)
    };
    let mut all = vec![
        worldspawn(&[]),
        group("9", "yard"),
        leaf("1", Some("9"), 0.0),
        stop("stop", "1", 8.0),
        leaf("2", None, 512.0),
        stop("stop", "2", 520.0),
    ];
    for (at, (label, id)) in gates.iter().enumerate() {
        let x = 1024.0 + 64.0 * at as f64;
        let named = [("name", "gate")];
        all.push(held("kinematic_waypoint", label, id, x, false, &named));
    }
    map(&all)
}

// Regression: --with-refs rewrote a key in one linked copy alone, and the
// copies on one link held different values.
#[test]
fn with_refs_rewrites_every_linked_copy_alike_or_refuses() {
    let rename = |label: &str| [format!("label:{label}"), "name=lock".to_string()];
    let run = |bench: &Bench, label: &str| {
        let [label, name] = rename(label);
        bench.run("set", &[&label, &name, "--with-refs"])
    };
    let next = |bench: &Bench| {
        let text = bench.text();
        let lines = text
            .lines()
            .filter_map(|line| line.strip_prefix("\"next\" "));
        lines.map(str::to_string).collect::<Vec<_>>()
    };

    // One gate, which both copies reach.
    let shared = Bench::new(&linked_stops(&[], &[("loose", "")]));
    ok(&run(&shared, "loose"));
    assert_eq!(next(&shared), ["\"lock\""; 2]);

    let two = [("near", "9"), ("loose", "")];
    let parted = Bench::new(&linked_stops(&[], &two));
    let before = parted.text();
    for label in ["near", "loose"] {
        let output = run(&parted, label);
        let says = ["`next` of", "`link:leaf`", "`unlink "];
        assert_refused_unchanged(&parted, &before, &output, &says);
    }

    // A protected key is each copy's own.
    let own = [("_tb_protected_properties", "next")];
    let own = Bench::new(&linked_stops(&own, &two));
    ok(&run(&own, "near"));
    assert_eq!(next(&own), ["\"lock\"", "\"gate\""]);
}
