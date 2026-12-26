//! The report on lights an edit gives to another mover, or to none.
//!
//! See: context/lib/testing_guide.md

use super::clone_tests::ok;
use super::tests::{Bench, json};
use crate::map::test_maps::{entity, map, plain, worldspawn};

type Keys<'a> = &'a [(&'a str, &'a str)];

fn with(base: Keys<'_>, extra: Keys<'_>, brushes: &[String]) -> String {
    let keys: Vec<(&str, &str)> = base.iter().chain(extra).copied().collect();
    entity(0, &keys, brushes)
}

fn group(id: &str, extra: Keys<'_>) -> String {
    let keys = [
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", "hall"),
        ("_tb_id", id),
    ];
    with(&keys, extra, &[])
}

/// A dynamic light at `x,8,8`.
fn lamp(x: u32, extra: Keys<'_>) -> String {
    let origin = format!("{x} 8 8");
    let keys = [
        ("classname", "light_dynamic"),
        ("origin", origin.as_str()),
        ("_falloff_range", "256"),
    ];
    with(&keys, extra, &[])
}

/// A mover whose brush stands at `x`.
fn door(x: f64, extra: Keys<'_>) -> String {
    let keys = [("classname", "kinematic_mover"), ("path", "way")];
    with(
        &keys,
        extra,
        &[plain([x, 0.0, 64.0], [x + 16.0, 16.0, 80.0])],
    )
}

const IN_HALL: (&str, &str) = ("_tb_group", "1");
const LEFT: (&str, &str) = ("name", "left");

fn bench(entities: &[String]) -> Bench {
    let mut all = vec![worldspawn(&[])];
    all.extend_from_slice(entities);
    Bench::new(&map(&all))
}

/// The notes of `verb` on `bench` about what a light rides.
fn notes(bench: &Bench, verb: &str, args: &[&str]) -> Vec<String> {
    let output = bench.run(verb, &[args, &["--json"]].concat());
    ok(&output);
    let report = json(&output);
    let notes = report["notes"].as_array().expect("the notes");
    let notes = notes.iter().map(|note| note.as_str().expect("text"));
    notes
        .filter(|note| note.contains("ride"))
        .map(str::to_string)
        .collect()
}

#[track_caller]
fn says(notes: &[String], parts: &[&str]) {
    let [note] = notes else {
        panic!("one note: {notes:?}");
    };
    for part in parts {
        assert!(note.contains(part), "`{part}`: {note}");
    }
}

#[test]
fn an_edit_that_moves_a_light_to_another_mover_reports_it() {
    // A door added beside the light, named only then.
    let bench = bench(&[
        group("1", &[]),
        lamp(8, &[IN_HALL]),
        lamp(24, &[IN_HALL]),
        door(64.0, &[IN_HALL]),
    ]);
    let door = "kind:entity class:kinematic_mover";
    let door: Vec<&str> = door.split(' ').collect();
    let named = notes(&bench, "set", &[&door[..], &["name=left"]].concat());
    says(
        &named,
        &[
            "light_dynamic@8,8,8, light_dynamic@24,8,8 now ride ",
            "rode nothing before",
            "a group of their own",
        ],
    );
    // Its copy in the same group, of the same name.
    let cloned = notes(&bench, "clone", &[&door[..], &["--by", "64,0,0"]].concat());
    says(
        &cloned,
        &["no longer ride ", "2 movers", "a group of their own"],
    );
}

#[test]
fn a_light_added_beside_a_mover_rides_it() {
    let bench = bench(&[group("1", &[]), door(64.0, &[IN_HALL, LEFT])]);
    let args = [
        "light_dynamic",
        "--origin",
        "8,8,8",
        "_falloff_range=256",
        "--into",
        "group#1",
    ];
    says(
        &notes(&bench, "add", &args),
        &["light_dynamic@8,8,8 now rides ", "it rode nothing before"],
    );
    assert!(notes(&bench, "set", &["light_dynamic@8,8,8", "light=200"]).is_empty());
    says(
        &notes(&bench, "remove", &["class:kinematic_mover"]),
        &["no longer rides ", "the edit removed it"],
    );
}

/// With the door in a group of its own inside the hall's, or no mover in
/// it, the hall's lamps ride nothing, and neither does a baked one.
#[test]
fn a_light_that_rides_nothing_either_way_is_not_reported() {
    let nested = bench(&[
        group("1", &[]),
        lamp(8, &[IN_HALL]),
        group("2", &[IN_HALL]),
        door(64.0, &[("_tb_group", "2")]),
    ]);
    assert!(notes(&nested, "set", &["class:kinematic_mover", "name=left"]).is_empty());
    for keys in [
        &[IN_HALL, ("carrier", "right")][..],
        &[IN_HALL, ("_bake_only", "1")],
    ] {
        let bench = bench(&[
            group("1", &[]),
            lamp(8, keys),
            door(64.0, &[IN_HALL]),
            door(128.0, &[("name", "right")]),
        ]);
        let unnamed = "kinematic_mover[64,0,64..80,16,80]";
        assert!(notes(&bench, "set", &[unnamed, "name=left"]).is_empty());
    }
}

#[test]
fn a_container_verb_that_changes_a_ride_reports_it() {
    let bench = bench(&[lamp(8, &[]), door(64.0, &[LEFT]), door(128.0, &[])]);
    let lamp_and_door = ["light_dynamic@8,8,8", "kinematic_mover[64,0,64..80,16,80]"];
    assert!(notes(&bench, "group", &["class:light_dynamic", "--name", "alone"]).is_empty());
    ok(&bench.run("ungroup", &["group:alone"]));
    says(
        &notes(
            &bench,
            "group",
            &[&lamp_and_door[..], &["--name", "booth"]].concat(),
        ),
        &["light_dynamic@8,8,8 now rides ", "it rode nothing before"],
    );
    let second = "kinematic_mover[128,0,64..144,16,80]";
    says(
        &notes(&bench, "put", &[second, "--into", "group:booth"]),
        &["no longer rides ", "2 movers", "a group of their own"],
    );
    says(
        &notes(&bench, "put", &[second, "--into", "layer#default"]),
        &["now rides "],
    );
    says(
        &notes(&bench, "ungroup", &["group:booth"]),
        &["no longer rides ", "no mover shares its group"],
    );
}

/// A light its own `carrier` binds, and a baked one, ride as before.
#[test]
fn grouping_a_light_that_no_group_carries_reports_nothing() {
    for keys in [&[("carrier", "right")][..], &[("_bake_only", "1")]] {
        let bench = bench(&[
            lamp(8, keys),
            door(64.0, &[LEFT]),
            door(128.0, &[("name", "right")]),
        ]);
        let args = [
            "light_dynamic@8,8,8",
            "kinematic_mover[64,0,64..80,16,80]",
            "--name",
            "booth",
        ];
        assert!(notes(&bench, "group", &args).is_empty(), "{keys:?}");
    }
}

/// Another mover of the name a loose light's `carrier` gives unbinds it.
#[test]
fn a_second_mover_of_a_name_frees_what_rode_the_first() {
    let bench = bench(&[lamp(8, &[("carrier", "left")]), door(64.0, &[LEFT])]);
    let args = ["class:kinematic_mover", "--by", "64,0,0"];
    let cloned = notes(&bench, "clone", &args);
    says(
        &cloned,
        &["light_dynamic@8,8,8 no longer rides ", "all named `left`"],
    );
    let second = "kinematic_mover[128,0,64..144,16,80]";
    says(
        &notes(&bench, "set", &[second, "name=right"]),
        &["now rides ", "`carrier` names", "rode nothing before"],
    );
}

/// A copied group's lamps keep to their own door, linked or not, though the
/// doors share a name.
#[test]
fn copies_of_a_group_leave_each_light_on_its_own_mover() {
    for linked in [&["--linked"][..], &[]] {
        let bench = bench(&[
            group("1", &[]),
            lamp(8, &[IN_HALL]),
            lamp(24, &[IN_HALL, ("carrier", "left")]),
            door(64.0, &[IN_HALL, LEFT]),
        ]);
        let args = [&["group#1", "--by", "512,0,0"][..], linked].concat();
        let told = notes(&bench, "clone", &args);
        assert!(!told.iter().any(|note| note.contains("ride")), "{told:?}");
    }
}

/// The report's way out for movers in linked copies, walked: `set` alone
/// reaches every copy.
#[test]
fn movers_of_one_name_in_linked_copies_are_told_apart_by_unlinking() {
    let bench = bench(&[
        lamp(40, &[("carrier", "left")]),
        group("1", &[("_tb_linked_group_id", "booth")]),
        lamp(8, &[IN_HALL]),
        door(64.0, &[IN_HALL, LEFT]),
    ]);
    let cloned = notes(&bench, "clone", &["group#1", "--by", "512,0,0", "--linked"]);
    says(
        &cloned,
        &[
            "light_dynamic@40,8,8 no longer rides",
            "all named `left`",
            "reaches every copy",
            "`unlink 'group#2'` first",
        ],
    );
    ok(&bench.run("unlink", &["group#2"]));
    let told = notes(&bench, "set", &["group#2/name:left", "name=right"]);
    says(&told, &["light_dynamic@40,8,8 now rides name:left"]);
}

/// A copied door and lamp, once told apart, are as their sources were; the
/// copy of a door alone is not.
#[test]
fn a_copied_light_on_its_own_movers_copy_is_not_reported() {
    use super::chain::Lineage;
    use crate::map::index::Index;
    use crate::map::test_maps::parse;

    let pair = |id, x: f64, lamp_x, name| {
        [
            group(id, &[]),
            lamp(lamp_x, &[("_tb_group", id)]),
            door(x, &[("_tb_group", id), ("name", name)]),
        ]
    };
    let mut entities = vec![worldspawn(&[])];
    entities.extend(pair("1", 64.0, 8, "left"));
    let before = parse(&map(&entities));
    let kept = before.entities.len();
    entities.extend(pair("2", 128.0, 136, "right"));
    let mut after = parse(&map(&entities));
    let mut copied = Lineage::default();
    let (read, now) = (Index::build(&before), Index::build(&after));
    let node = |at: usize| now.view.document.entities[at].id;
    copied.extend([(node(kept + 1), read.view.document.entities[2].id)]);
    let lone = super::rides::changes(&read, &now, &copied);
    assert_eq!(lone.len(), 1, "{lone:?}");
    copied.extend([(node(kept + 2), read.view.document.entities[3].id)]);
    assert!(super::rides::changes(&read, &now, &copied).is_empty());
    drop(now);
    after.entities.truncate(kept);
    assert!(super::rides::changes(&read, &Index::build(&after), &copied).is_empty());
}
