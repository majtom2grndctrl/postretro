//! Edits inside linked groups: every instance takes the operation in its
//! own frame, and the instances stay copies.
//!
//! See: context/lib/testing_guide.md

use std::rc::Rc;

use super::linked::{Links, Place};
use super::tests::{Bench, json};
use crate::map::fgd::Definitions;
use crate::map::output::Output;
use crate::map::test_maps::{entity, map, parse, plain, worldspawn};
use crate::map::view::View;

/// A quarter turn about z, then 512 along x.
const TURNED: &str = "0 -1 0 512 1 0 0 0 0 0 1 0 0 0 0 1";
/// Mirrored across x, then -512 along x.
const MIRRORED: &str = "-1 0 0 -512 0 1 0 0 0 0 1 0 0 0 0 1";

fn group(
    number: usize,
    id: &str,
    link: &str,
    extra: &[(&str, &str)],
    brushes: &[String],
) -> String {
    let mut keys = vec![
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", "room"),
        ("_tb_id", id),
        ("_tb_linked_group_id", link),
    ];
    keys.extend_from_slice(extra);
    entity(number, &keys, brushes)
}

fn light(number: usize, origin: &str, group: &str, extra: &[(&str, &str)]) -> String {
    let mut keys = vec![
        ("classname", "light"),
        ("origin", origin),
        ("_falloff_range", "256"),
    ];
    keys.extend_from_slice(extra);
    keys.push(("_tb_group", group));
    entity(number, &keys, &[])
}

/// Link `room` in three instances: as authored at the origin, turned a
/// quarter and moved to x 512, and mirrored across x to x -512. Each holds
/// a 64 x 32 x 16 box and a light 16, 8, 8 into it, with `extra` keys per
/// instance.
fn rooms(extra: [&[(&str, &str)]; 3]) -> String {
    map(&[
        worldspawn(&[]),
        group(1, "1", "room", &[], &[plain([0.0; 3], [64.0, 32.0, 16.0])]),
        light(2, "16 8 8", "1", extra[0]),
        group(
            3,
            "2",
            "room",
            &[("_tb_transformation", TURNED)],
            &[plain([480.0, 0.0, 0.0], [512.0, 64.0, 16.0])],
        ),
        light(4, "504 16 8", "2", extra[1]),
        group(
            5,
            "3",
            "room",
            &[("_tb_transformation", MIRRORED)],
            &[plain([-576.0, 0.0, 0.0], [-512.0, 32.0, 16.0])],
        ),
        light(6, "-528 8 8", "3", extra[2]),
    ])
}

fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

pub(super) fn refuses(bench: &Bench, verb: &str, args: &[&str], says: &[&str]) {
    let before = bench.text();
    let output = bench.run(verb, args);
    assert_eq!(output.code, 1, "{args:?}: {output:?}");
    assert_eq!(bench.text(), before, "{args:?} wrote");
    for text in says {
        assert!(
            output.stderr.contains(text),
            "`{text}` for {args:?}: {}",
            output.stderr
        );
    }
}

/// Whether every link in `text` proves its instances copies.
pub(super) fn proves(text: &str) -> bool {
    let document = parse(text);
    let view = View::of(&document);
    let links = Links::of(&view, &Rc::new(Definitions::of(None)), |_| String::new());
    (0..links.links.len()).all(|link| {
        let place = Place {
            link,
            instance: 0,
            position: 0,
        };
        links.counterparts(&document, place).is_ok()
    })
}

/// The values `key` holds on each `classname` entity, in file order.
fn values(text: &str, classname: &str, key: &str) -> Vec<Option<String>> {
    parse(text)
        .entities
        .iter()
        .filter(|entity| entity.classname() == classname)
        .map(|entity| entity.property(key).map(str::to_string))
        .collect()
}

fn some(values: &[&str]) -> Vec<Option<String>> {
    values.iter().map(|value| Some(value.to_string())).collect()
}

fn notes(output: &Output) -> Vec<String> {
    json(output)["notes"]
        .as_array()
        .expect("notes")
        .iter()
        .map(|note| note.as_str().expect("a note").to_string())
        .collect()
}

#[test]
fn linked_add_set_move_remove_land_in_every_instance_frame() {
    let before = rooms([&[("light", "100")]; 3]);
    assert!(proves(&before));
    let bench = Bench::new(&before);

    ok(&bench.run("set", &["light@16,8,8", "light=200"]));
    assert_eq!(values(&bench.text(), "light", "light"), some(&["200"; 3]));

    ok(&bench.run(
        "add",
        &[
            "projectile_trap",
            "--origin",
            "32,8,8",
            "--into",
            "group#1",
            "angles=0 0 0",
        ],
    ));
    let after = bench.text();
    assert_eq!(
        values(&after, "projectile_trap", "origin"),
        some(&["32 8 8", "504 32 8", "-544 8 8"])
    );
    // TrenchBroom's pitch is `-asin(0)`, which streams as `-0`.
    assert_eq!(
        values(&after, "projectile_trap", "angles"),
        some(&["0 0 0", "0 90 0", "0 180 0"])
    );
    assert_eq!(
        values(&after, "projectile_trap", "_tb_group"),
        some(&["1", "2", "3"])
    );
    assert!(proves(&after), "{after}");

    ok(&bench.run("move", &["light@16,8,8", "0,8,0"]));
    let after = bench.text();
    assert_eq!(
        values(&after, "light", "origin"),
        some(&["16 16 8", "496 16 8", "-528 16 8"])
    );
    assert!(proves(&after), "{after}");

    ok(&bench.run("move", &["brush[0,0,0..64,32,16]", "0,0,8"]));
    let after = bench.text();
    assert!(
        after.contains("( 480 0 8 )") || after.contains("( 480 64 8 )"),
        "{after}"
    );
    assert!(proves(&after), "{after}");

    ok(&bench.run("remove", &["light@16,16,8"]));
    let after = bench.text();
    assert!(values(&after, "light", "origin").is_empty(), "{after}");
    assert_eq!(values(&after, "projectile_trap", "origin").len(), 3);
    assert!(proves(&after), "{after}");
}

#[test]
fn linked_relative_set_writes_source_result_and_flags_differing_copies() {
    let bench = Bench::new(&rooms([
        &[("light", "100")],
        &[("light", "200")],
        &[("light", "100")],
    ]));
    let output = bench.run("set", &["light@16,8,8", "light*=2", "--json"]);
    ok(&output);
    assert_eq!(values(&bench.text(), "light", "light"), some(&["200"; 3]));
    let flagged = notes(&output);
    assert_eq!(flagged.len(), 1, "{flagged:?}");
    assert!(flagged[0].starts_with("light@504,16,8"), "{flagged:?}");
    assert!(flagged[0].contains("held `light` 200"), "{flagged:?}");
}

#[test]
fn linked_set_through_members_term_applies_once_from_first_instance() {
    let bench = Bench::new(&rooms([
        &[("light", "100")],
        &[("light", "200")],
        &[("light", "300")],
    ]));
    let output = bench.run(
        "set",
        &["--all", "members:room", "class:light", "light*=2", "--json"],
    );
    ok(&output);
    assert_eq!(values(&bench.text(), "light", "light"), some(&["200"; 3]));
    assert_eq!(notes(&output).len(), 2, "{output:?}");
}

#[test]
fn linked_missing_key_in_a_copy_is_written_and_flagged_and_in_source_refuses() {
    let before = rooms([&[("light", "100")], &[], &[("light", "100")]]);
    let bench = Bench::new(&before);
    let output = bench.run("set", &["light@16,8,8", "light*=2", "--json"]);
    ok(&output);
    assert_eq!(values(&bench.text(), "light", "light"), some(&["200"; 3]));
    let flagged = notes(&output);
    assert_eq!(flagged.len(), 1, "{flagged:?}");
    assert!(flagged[0].contains("had no `light`"), "{flagged:?}");

    let bench = Bench::new(&before);
    refuses(
        &bench,
        "set",
        &["light@504,16,8", "light*=2"],
        &["has no `light`"],
    );
}

#[test]
fn linked_protected_key_changes_in_selected_instances_only() {
    let protected = [("light", "100"), ("_tb_protected_properties", "light")];
    let before = rooms([&protected, &protected, &protected]);
    let bench = Bench::new(&before);
    ok(&bench.run("set", &["light@504,16,8", "light*=2"]));
    assert_eq!(
        values(&bench.text(), "light", "light"),
        some(&["100", "200", "100"])
    );

    let bench = Bench::new(&rooms([
        &[("light", "100"), ("_tb_protected_properties", "light")],
        &[("light", "200"), ("_tb_protected_properties", "light")],
        &[("light", "300"), ("_tb_protected_properties", "light")],
    ]));
    ok(&bench.run("set", &["--all", "members:room", "class:light", "light*=2"]));
    assert_eq!(
        values(&bench.text(), "light", "light"),
        some(&["200", "400", "600"])
    );
}

#[test]
fn linked_protected_union_reports_each_instance_and_rounds_each() {
    let both = ("_tb_protected_properties", "_color;light");
    let bench = Bench::new(&rooms([
        &[("_color", "200 200 200"), ("light", "300"), both],
        &[("_color", "230 200 160"), ("light", "301"), both],
        &[("_color", "200 200 200"), ("light", "300"), both],
    ]));
    refuses(
        &bench,
        "set",
        &["--all", "members:room", "class:light", "_color+=40 40 40"],
        &["light@504,16,8"],
    );
    let output = bench.run(
        "set",
        &[
            "--all",
            "members:room",
            "class:light",
            "light*=1.5",
            "--json",
        ],
    );
    ok(&output);
    assert_eq!(
        values(&bench.text(), "light", "light"),
        some(&["450", "452", "450"])
    );
    let rounded = notes(&output);
    assert!(
        rounded.iter().any(|note| note.starts_with("light@504,16,8")
            && note.contains("451.5")
            && note.contains("452")),
        "{rounded:?}"
    );
}

#[test]
fn linked_key_protected_in_one_instance_leaves_unselected_values() {
    // Protected in the source only: the copies keep theirs.
    let bench = Bench::new(&rooms([
        &[("light", "100"), ("_tb_protected_properties", "light")],
        &[("light", "200")],
        &[("light", "300")],
    ]));
    ok(&bench.run("set", &["light@16,8,8", "light=150"]));
    assert_eq!(
        values(&bench.text(), "light", "light"),
        some(&["150", "200", "300"])
    );
    // Protected in a copy only: the source's edit leaves that copy alone.
    let bench = Bench::new(&rooms([
        &[("light", "100")],
        &[("light", "200"), ("_tb_protected_properties", "light")],
        &[("light", "300")],
    ]));
    ok(&bench.run("set", &["light@16,8,8", "light=150"]));
    assert_eq!(
        values(&bench.text(), "light", "light"),
        some(&["150", "200", "300"])
    );
}

/// Link `outer` in two instances, each holding an instance of link
/// `inner` (`group#2` and `group#4`) with a light in it.
fn nested_links() -> String {
    map(&[
        worldspawn(&[]),
        group(1, "1", "outer", &[], &[plain([0.0; 3], [64.0; 3])]),
        group(2, "2", "inner", &[("_tb_group", "1")], &[]),
        light(3, "16 8 8", "2", &[]),
        group(4, "3", "outer", &[], &[plain([0.0; 3], [64.0; 3])]),
        group(5, "4", "inner", &[("_tb_group", "3")], &[]),
        light(6, "16 8 8", "4", &[]),
    ])
}

/// A group named `name` with `_tb_id` `id`, then `extra` keys.
fn named_group(
    number: usize,
    id: &str,
    name: &str,
    extra: &[(&str, &str)],
    brushes: &[String],
) -> String {
    let mut keys = vec![
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", name),
        ("_tb_id", id),
    ];
    keys.extend_from_slice(extra);
    entity(number, &keys, brushes)
}

#[test]
fn linked_edit_in_nested_or_unproved_link_refuses_naming_it() {
    let bench = Bench::new(&nested_links_with_a_loose_inner());
    refuses(
        &bench,
        "set",
        &["--all", "light@16,8,8~1", "light=200"],
        &["`link:inner` nests"],
    );

    // The copy's light sits elsewhere: not a copy.
    let unproved = rooms([&[], &[], &[]]).replace("\"-528 8 8\"", "\"-520 8 8\"");
    let bench = Bench::new(&unproved);
    refuses(
        &bench,
        "set",
        &["light@16,8,8", "light=200"],
        &["`link:room` are not proved copies"],
    );
}

#[test]
fn linked_whole_instance_move_and_remove_change_that_instance_only() {
    let before = rooms([&[]; 3]);
    let bench = Bench::new(&before);
    ok(&bench.run("move", &["group#2", "0,0,64"]));
    assert_eq!(
        values(&bench.text(), "light", "origin"),
        some(&["16 8 8", "504 16 72", "-528 8 8"])
    );
    assert!(proves(&bench.text()));

    // Every instance whole: each by the vector itself, none mirrored.
    let bench = Bench::new(&before);
    ok(&bench.run("move", &["--all", "kind:group", "0,8,0"]));
    assert_eq!(
        values(&bench.text(), "light", "origin"),
        some(&["16 16 8", "504 24 8", "-528 16 8"])
    );
    assert!(proves(&bench.text()));

    let bench = Bench::new(&before);
    ok(&bench.run("remove", &["group#3"]));
    assert_eq!(
        values(&bench.text(), "light", "origin"),
        some(&["16 8 8", "504 16 8"])
    );
}

#[test]
fn linked_whole_instance_and_member_of_another_move_once_each() {
    // The mirrored instance sits in an unlinked group `hall`, so
    // `members:????`, for `hall` and `room` but not the default layer, holds
    // it whole, and every member of the other two.
    let hall = entity(
        7,
        &[
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_name", "hall"),
            ("_tb_id", "9"),
        ],
        &[],
    );
    let before = rooms([&[]; 3]).replace(
        &format!("\"_tb_transformation\" \"{MIRRORED}\"\n"),
        &format!("\"_tb_transformation\" \"{MIRRORED}\"\n\"_tb_group\" \"9\"\n"),
    ) + &hall;
    let bench = Bench::new(&before);
    let output = bench.run("move", &["--all", "members:????", "0,8,0", "--json"]);
    ok(&output);
    let after = bench.text();
    assert!(proves(&after), "{after}");
    // The whole instance moved by the vector, and took the member's move
    // in its own frame too.
    assert_eq!(
        values(&after, "light", "origin"),
        some(&["16 16 8", "496 16 8", "-528 24 8"])
    );
    let report = json(&output);
    let mut olds: Vec<&str> = report["changed"]
        .as_array()
        .expect("changed")
        .iter()
        .map(|entry| entry["old"].as_str().expect("old"))
        .collect();
    let count = olds.len();
    olds.sort_unstable();
    olds.dedup();
    assert_eq!(olds.len(), count, "{report}");
}

#[test]
fn linked_facing_of_unpinned_class_refuses_naming_link() {
    let bench = Bench::new(&rooms([&[]; 3]));
    refuses(
        &bench,
        "add",
        &[
            "not_a_class",
            "--origin",
            "32,8,8",
            "--into",
            "group#1",
            "angle=0",
        ],
        &["link:room"],
    );
}

/// An instance of the point-only link `lamps`, placed by `transform`.
fn point_group(number: usize, id: &str, transform: Option<&str>) -> String {
    let mut keys = vec![
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", "lamps"),
        ("_tb_id", id),
        ("_tb_linked_group_id", "lamps"),
    ];
    if let Some(transform) = transform {
        keys.push(("_tb_transformation", transform));
    }
    entity(number, &keys, &[])
}

/// A projectile trap at `origin` in group `group`, facing by `facing`.
fn trap(number: usize, origin: &str, facing: (&str, &str), group: &str) -> String {
    entity(
        number,
        &[
            ("classname", "projectile_trap"),
            ("origin", origin),
            facing,
            ("_tb_group", group),
        ],
        &[],
    )
}

/// Link `lamps` in two instances, as authored and turned a quarter to x
/// 512, each holding one trap, facing by `first` and `second`.
fn lamps(first: (&str, &str), second: (&str, &str)) -> String {
    map(&[
        worldspawn(&[]),
        point_group(1, "1", None),
        trap(2, "16 8 8", first, "1"),
        point_group(3, "2", Some(TURNED)),
        trap(4, "504 16 8", second, "2"),
    ])
}

#[test]
fn linked_point_only_link_mirrors_with_placements_and_refuses_without() {
    let placed = lamps(("angles", "0 0 0"), ("angles", "0 90 0"));
    let bench = Bench::new(&placed);
    ok(&bench.run("set", &["projectile_trap@16,8,8", "weapon=dart"]));
    assert_eq!(
        values(&bench.text(), "projectile_trap", "weapon"),
        some(&["dart", "dart"])
    );

    // The copy faces the other way: the placement does not carry it.
    let unplaced = placed.replace("\"0 90 0\"", "\"0 270 0\"");
    let bench = Bench::new(&unplaced);
    refuses(
        &bench,
        "set",
        &["projectile_trap@16,8,8", "weapon=dart"],
        &["`link:lamps` are not proved copies"],
    );
}

#[test]
fn light_check_mirrored_protected_key_refuses_naming_instance() {
    let bench = Bench::new(&rooms([
        &[("_tb_protected_properties", "_falloff_range")],
        &[],
        &[],
    ]));
    // `rooms` gives every light 256; the second instance holds 64.
    let text = bench.text();
    let second = text.replacen(
        "\"origin\" \"504 16 8\"\n\"_falloff_range\" \"256\"",
        "\"origin\" \"504 16 8\"\n\"_falloff_range\" \"64\"",
        1,
    );
    bench.replace(&second);
    refuses(
        &bench,
        "set",
        &[
            "--all",
            "members:room",
            "class:light",
            "_falloff_range+=-100",
        ],
        &["compiler refuses", "light@504,16,8 (in linked instance"],
    );
}

#[test]
fn lock_mirrored_copy_in_locked_region_refuses() {
    let vault = entity(
        7,
        &[
            ("classname", "map_region"),
            ("name", "vault"),
            ("locked", "1"),
        ],
        &[plain([-600.0, -10.0, -10.0], [-500.0, 100.0, 100.0])],
    );
    let before = format!("{}{vault}", rooms([&[("light", "100")]; 3]));
    let bench = Bench::new(&before);
    refuses(
        &bench,
        "set",
        &["light@16,8,8", "light=200"],
        &["locked region `vault`"],
    );
    refuses(&bench, "remove", &["light@16,8,8"], &["vault"]);

    // The turned copy lands in a locked region.
    let gate = entity(
        7,
        &[
            ("classname", "map_region"),
            ("name", "gate"),
            ("locked", "1"),
        ],
        &[plain([400.0, -10.0, -10.0], [470.0, 100.0, 100.0])],
    );
    let before = format!("{}{gate}", rooms([&[]; 3]));
    let bench = Bench::new(&before);
    refuses(&bench, "move", &["light@16,8,8", "0,64,0"], &["gate"]);
}

#[test]
fn refs_removing_every_linked_carrier_refuses() {
    let door = entity(
        7,
        &[("classname", "kinematic_mover"), ("target", "lamp")],
        &[plain([1024.0; 3], [1088.0; 3])],
    );
    let named = [("name", "lamp")];
    let before = format!("{}{door}", rooms([&named; 3]));
    let bench = Bench::new(&before);
    refuses(&bench, "remove", &["light@16,8,8"], &["lamp"]);
}

#[test]
fn linked_light_angle_turns_into_each_instance_frame() {
    let bench = Bench::new(&rooms([&[]; 3]));
    ok(&bench.run("set", &["light@16,8,8", "angle=30", "--undeclared"]));
    assert_eq!(
        values(&bench.text(), "light", "angle"),
        some(&["30", "120", "150"])
    );
}

#[test]
fn refs_with_refs_rewrites_reference_once_in_each_instance() {
    let beacon = entity(
        7,
        &[
            ("classname", "light"),
            ("origin", "1024 0 64"),
            ("_falloff_range", "256"),
            ("name", "lamp"),
        ],
        &[],
    );
    let aimed = [("target", "lamp")];
    let before = format!("{}{beacon}", rooms([&aimed; 3]));
    let bench = Bench::new(&before);
    ok(&bench.run(
        "set",
        &[
            "light@1024,0,64",
            "name=beacon",
            "--with-refs",
            "--undeclared",
        ],
    ));
    let after = bench.text();
    assert_eq!(
        values(&after, "light", "target"),
        [
            Some("beacon".to_string()),
            Some("beacon".to_string()),
            Some("beacon".to_string()),
            None
        ]
    );
    assert!(proves(&after), "{after}");
}

#[test]
fn lock_whole_instance_holding_a_locked_member_refuses() {
    let vault = entity(
        7,
        &[
            ("classname", "map_region"),
            ("name", "vault"),
            ("locked", "1"),
        ],
        &[plain([-540.0, 0.0, 0.0], [-520.0, 20.0, 20.0])],
    );
    let bench = Bench::new(&format!("{}{vault}", rooms([&[]; 3])));
    refuses(&bench, "move", &["group#3", "0,0,64"], &["vault"]);
    refuses(&bench, "remove", &["group#3"], &["vault"]);
}

#[test]
fn linked_group_with_a_link_id_of_its_own_is_no_link() {
    // TrenchBroom 2026.2 writes a link id of its own on every group.
    let before = map(&[
        worldspawn(&[]),
        named_group(
            1,
            "1",
            "solo",
            &[("_tb_linked_group_id", "{a}")],
            &[plain([0.0; 3], [64.0, 32.0, 16.0])],
        ),
        light(2, "16 8 8", "1", &[("light", "100")]),
        named_group(
            3,
            "2",
            "outer",
            &[("_tb_linked_group_id", "{b}")],
            &[plain([256.0, 0.0, 0.0], [320.0, 32.0, 16.0])],
        ),
        named_group(
            4,
            "3",
            "inner",
            &[("_tb_linked_group_id", "{c}"), ("_tb_group", "2")],
            &[],
        ),
        light(5, "272 8 8", "3", &[("light", "100")]),
    ]);
    let bench = Bench::new(&before);
    // Inside a plain group nested in a plain group.
    ok(&bench.run("set", &["light@272,8,8", "light=200"]));
    assert_eq!(
        values(&bench.text(), "light", "light"),
        some(&["100", "200"])
    );
    ok(&bench.run("move", &["group#3", "0,8,0"]));
    // A plain group, whole.
    ok(&bench.run("remove", &["group#1"]));
    assert_eq!(
        values(&bench.text(), "light", "origin"),
        some(&["272 16 8"])
    );
}

#[test]
fn linked_removing_every_instance_of_a_link_succeeds() {
    let bench = Bench::new(&rooms([&[]; 3]));
    ok(&bench.run("remove", &["--all", "kind:group"]));
    let after = bench.text();
    assert!(values(&after, "light", "origin").is_empty(), "{after}");
    assert!(values(&after, "func_group", "_tb_id").is_empty(), "{after}");
}

#[test]
fn linked_whole_inner_instance_inside_an_outer_instance_refuses_naming_it() {
    let bench = Bench::new(&nested_links_with_a_loose_inner());
    refuses(&bench, "move", &["group#2", "0,0,8"], &["`link:inner`"]);
    refuses(&bench, "remove", &["group#2"], &["`link:inner`"]);
}

/// Raised 256 along z.
const RAISED: &str = "1 0 0 0 0 1 0 0 0 0 1 256 0 0 0 1";

/// `nested_links` with a third instance of `inner`, `group#5`, outside
/// every other link and raised 256, its light at 16, 8, 264.
fn nested_links_with_a_loose_inner() -> String {
    nested_links()
        + &group(7, "5", "inner", &[("_tb_transformation", RAISED)], &[])
        + &light(8, "16 8 264", "5", &[])
}

/// A nested link refuses per instance: its instance outside every other
/// link moves and goes whole, alone; one inside an outer instance, and an
/// edit inside any of its instances, still refuse.
#[test]
fn linked_whole_inner_instance_outside_every_other_link_moves_and_goes() {
    let before = nested_links_with_a_loose_inner();
    let bench = Bench::new(&before);
    ok(&bench.run("move", &["group#5", "0,0,8"]));
    assert_eq!(
        values(&bench.text(), "light", "origin"),
        some(&["16 8 8", "16 8 8", "16 8 272"])
    );

    let bench = Bench::new(&before);
    ok(&bench.run("remove", &["group#5"]));
    assert_eq!(
        values(&bench.text(), "light", "origin"),
        some(&["16 8 8", "16 8 8"])
    );

    let bench = Bench::new(&before);
    refuses(&bench, "move", &["group#2", "0,0,8"], &["`link:inner`"]);
    refuses(&bench, "remove", &["group#2"], &["`link:inner`"]);
    refuses(
        &bench,
        "set",
        &["light@16,8,264", "light=200"],
        &["`link:inner` nests"],
    );
}

/// `rooms` with a light holding `light` 100 and a `map_note` in each
/// instance; the first instance's note is at 32, 8, 8.
fn noted_rooms() -> String {
    let note = |number: usize, origin: &str, group: &str| {
        entity(
            number,
            &[
                ("classname", "map_note"),
                ("origin", origin),
                ("text", "fix this"),
                ("_tb_group", group),
            ],
            &[],
        )
    };
    map(&[
        worldspawn(&[]),
        group(1, "1", "room", &[], &[plain([0.0; 3], [64.0, 32.0, 16.0])]),
        light(2, "16 8 8", "1", &[("light", "100")]),
        note(3, "32 8 8", "1"),
        group(
            4,
            "2",
            "room",
            &[("_tb_transformation", TURNED)],
            &[plain([480.0, 0.0, 0.0], [512.0, 64.0, 16.0])],
        ),
        light(5, "504 16 8", "2", &[("light", "100")]),
        note(6, "504 32 8", "2"),
        group(
            7,
            "3",
            "room",
            &[("_tb_transformation", MIRRORED)],
            &[plain([-576.0, 0.0, 0.0], [-512.0, 32.0, 16.0])],
        ),
        light(8, "-528 8 8", "3", &[("light", "100")]),
        note(9, "-544 8 8", "3"),
    ])
}

#[test]
fn linked_resolve_removes_the_note_from_every_instance() {
    let before = noted_rooms();
    assert!(proves(&before));
    let bench = Bench::new(&before);
    ok(&bench.run(
        "set",
        &["light@16,8,8", "light=200", "--resolve", "map_note@32,8,8"],
    ));
    let after = bench.text();
    assert!(values(&after, "map_note", "origin").is_empty(), "{after}");
    assert_eq!(values(&after, "light", "light"), some(&["200"; 3]));
    assert!(proves(&after), "{after}");
}

/// O3 with a whole instance: removing the instance takes the named note,
/// and `--resolve` still takes its copy from every other instance.
#[test]
fn linked_resolve_of_a_note_in_a_removed_instance_removes_its_copies() {
    let bench = Bench::new(&noted_rooms());
    ok(&bench.run("remove", &["group#1", "--resolve", "map_note@32,8,8"]));
    let after = bench.text();
    assert!(values(&after, "map_note", "origin").is_empty(), "{after}");
    assert_eq!(
        values(&after, "light", "origin"),
        some(&["504 16 8", "-528 8 8"])
    );
    assert!(proves(&after), "{after}");
}

#[test]
fn linked_point_only_add_without_facing_key_keeps_instances_copies() {
    let bench = Bench::new(&lamps(("angles", "0 0 0"), ("angles", "0 90 0")));
    ok(&bench.run(
        "add",
        &["projectile_trap", "--origin", "32,8,8", "--into", "group#1"],
    ));
    let after = bench.text();
    assert_eq!(
        values(&after, "projectile_trap", "origin"),
        some(&["16 8 8", "32 8 8", "504 16 8", "504 32 8"])
    );
    // The reference's new trap has no facing key; its copy's is turned.
    let facing = values(&after, "projectile_trap", "angles");
    assert_eq!(facing[1], None, "{after}");
    assert!(facing[3].is_some(), "{after}");
    assert!(proves(&after), "{after}");
}

#[test]
fn linked_point_only_up_angle_matches_only_up() {
    // `angle` -1 faces up, which a yaw of 359 does not.
    let bench = Bench::new(&lamps(("angle", "359"), ("angle", "-1")));
    refuses(
        &bench,
        "set",
        &["projectile_trap@16,8,8", "weapon=dart"],
        &["`link:lamps` are not proved copies"],
    );
    let bench = Bench::new(&lamps(("angle", "-1"), ("angle", "-1")));
    ok(&bench.run("set", &["projectile_trap@16,8,8", "weapon=dart"]));
}

#[test]
fn linked_plain_group_and_member_of_another_instance_move_once_each() {
    // Each instance holds its light in a plain group. `members:pick` takes
    // the first instance's group (the first instance is `pick`) and the
    // second instance's light (its group is `pick`), whose copy the first
    // group holds.
    let before = map(&[
        worldspawn(&[]),
        named_group(
            1,
            "1",
            "pick",
            &[("_tb_linked_group_id", "room")],
            &[plain([0.0; 3], [64.0, 32.0, 16.0])],
        ),
        named_group(2, "11", "sub", &[("_tb_group", "1")], &[]),
        light(3, "16 8 8", "11", &[]),
        named_group(
            4,
            "2",
            "room",
            &[
                ("_tb_linked_group_id", "room"),
                ("_tb_transformation", TURNED),
            ],
            &[plain([480.0, 0.0, 0.0], [512.0, 64.0, 16.0])],
        ),
        named_group(5, "12", "pick", &[("_tb_group", "2")], &[]),
        light(6, "504 16 8", "12", &[]),
        named_group(
            7,
            "3",
            "room",
            &[
                ("_tb_linked_group_id", "room"),
                ("_tb_transformation", MIRRORED),
            ],
            &[plain([-576.0, 0.0, 0.0], [-512.0, 32.0, 16.0])],
        ),
        named_group(8, "13", "sub", &[("_tb_group", "3")], &[]),
        light(9, "-528 8 8", "13", &[]),
    ]);
    assert!(proves(&before));
    let bench = Bench::new(&before);
    ok(&bench.run("move", &["--all", "members:pick", "0,8,0"]));
    let after = bench.text();
    assert_eq!(
        values(&after, "light", "origin"),
        some(&["16 16 8", "496 16 8", "-528 16 8"])
    );
    assert!(proves(&after), "{after}");
}

#[test]
fn lock_selected_linked_copy_is_tested_once() {
    let vault = entity(
        7,
        &[
            ("classname", "map_region"),
            ("name", "vault"),
            ("locked", "1"),
        ],
        &[plain([-600.0, -10.0, -10.0], [-500.0, 100.0, 100.0])],
    );
    let bench = Bench::new(&format!("{}{vault}", rooms([&[]; 3])));
    let output = bench.run(
        "set",
        &[
            "--all",
            "members:room",
            "class:light",
            "light=200",
            "--force-lock",
            "--json",
        ],
    );
    ok(&output);
    let forced: Vec<String> = notes(&output)
        .into_iter()
        .filter(|note| note.contains("--force-lock"))
        .collect();
    assert_eq!(forced.len(), 1, "{forced:?}");
}

/// O16, whole instances: removing one instance leaves the `name` its
/// copies carry; removing every instance drops it and refuses.
#[test]
fn refs_removing_one_whole_linked_instance_passes_and_every_instance_refuses() {
    let door = entity(
        7,
        &[("classname", "kinematic_mover"), ("target", "lamp")],
        &[plain([1024.0; 3], [1088.0; 3])],
    );
    let named = [("name", "lamp")];
    let before = format!("{}{door}", rooms([&named; 3]));
    let bench = Bench::new(&before);
    let output = bench.run("remove", &["group#2"]);
    ok(&output);
    assert!(
        output.stdout.contains("still carried by"),
        "{}",
        output.stdout
    );
    let after = bench.text();
    assert_eq!(values(&after, "light", "name"), some(&["lamp", "lamp"]));
    assert!(after.contains("\"target\" \"lamp\""), "{after}");

    let bench = Bench::new(&before);
    refuses(
        &bench,
        "remove",
        &["--all", "kind:group"],
        &["`lamp`", "target = lamp"],
    );
}

/// `rooms` with the turned and the mirrored instance inside an unlinked
/// group `hall` (`_tb_id` 9), so `members:hall kind:group` selects those two
/// instances whole and nothing else.
fn rooms_in_hall() -> String {
    let hall = entity(
        7,
        &[
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_name", "hall"),
            ("_tb_id", "9"),
        ],
        &[],
    );
    let mut text = rooms([&[]; 3]);
    for transform in [TURNED, MIRRORED] {
        text = text.replace(
            &format!("\"_tb_transformation\" \"{transform}\"\n"),
            &format!("\"_tb_transformation\" \"{transform}\"\n\"_tb_group\" \"9\"\n"),
        );
    }
    text + &hall
}

/// The text of instance `_tb_id` `id`: its group entity and its members,
/// each without its `// entity N` comment, which a removal renumbers.
fn instance_text(text: &str, id: &str) -> String {
    let own = format!("\"_tb_id\" \"{id}\"");
    let member = format!("\"_tb_group\" \"{id}\"");
    text.split("// entity ")
        .skip(1)
        .filter(|block| block.lines().any(|line| line == own || line == member))
        .map(|block| block.split_once('\n').map_or("", |(_, rest)| rest))
        .collect()
}

/// O8: moving or removing one or two whole instances of three leaves every
/// other instance's text as read.
#[test]
fn linked_whole_instance_move_and_remove_leave_other_instances_byte_identical() {
    let before = rooms_in_hall();
    assert!(proves(&before));
    let two = ["--all", "members:hall", "kind:group"];
    let cases: [(&str, Vec<&str>, &[&str]); 4] = [
        ("move", vec!["group#2", "0,0,64"], &["1", "3"]),
        ("remove", vec!["group#2"], &["1", "3"]),
        ("move", [&two[..], &["0,0,64"][..]].concat(), &["1"]),
        ("remove", two.to_vec(), &["1"]),
    ];
    for (verb, args, kept) in cases {
        let bench = Bench::new(&before);
        ok(&bench.run(verb, &args));
        let after = bench.text();
        assert_ne!(after, before, "{verb} {args:?}");
        for id in kept {
            let held = instance_text(&before, id);
            assert!(held.contains("\"classname\" \"light\""), "{held}");
            assert_eq!(
                instance_text(&after, id),
                held,
                "{verb} {args:?} changed instance {id}: {after}"
            );
        }
    }

    // Two whole instances: each by the vector once.
    let bench = Bench::new(&before);
    ok(&bench.run("move", &[&two[..], &["0,0,64"][..]].concat()));
    assert_eq!(
        values(&bench.text(), "light", "origin"),
        some(&["16 8 8", "504 16 72", "-528 8 72"])
    );
}

/// The `--json` report lists each instance's mirrored copy as changed.
#[test]
fn linked_json_report_lists_every_mirrored_copy() {
    let bench = Bench::new(&rooms([&[("light", "100")]; 3]));
    let output = bench.run("set", &["light@16,8,8", "light=200", "--json"]);
    ok(&output);
    let report = json(&output);
    assert_eq!(report["file"], bench.path.as_str());
    let changed = report["changed"].as_array().expect("changed");
    let mut olds: Vec<&str> = changed
        .iter()
        .map(|entry| entry["old"].as_str().expect("old"))
        .collect();
    olds.sort_unstable();
    assert_eq!(
        olds,
        ["light@-528,8,8", "light@16,8,8", "light@504,16,8"],
        "{report}"
    );
    for entry in changed {
        assert_eq!(entry["kind"], "entity", "{report}");
        assert_eq!(entry["new"], entry["old"], "{report}");
        assert_eq!(entry["keys"][0]["key"], "light", "{report}");
        assert_eq!(entry["keys"][0]["old"], "100", "{report}");
        assert_eq!(entry["keys"][0]["new"], "200", "{report}");
    }
}

/// Link `lamps` holding one light per instance: `authored` at 16, 8, 8 as
/// authored, and `turned` at 504, 16, 8, turned a quarter to x 512. The
/// turned instance comes first in the file when `turned_first`, so it is
/// the reference the other is proved against.
fn lit_lamps(authored: &[(&str, &str)], turned: &[(&str, &str)], turned_first: bool) -> String {
    let (authored_at, turned_at) = if turned_first { (3, 1) } else { (1, 3) };
    let mut instances = [
        (
            authored_at,
            point_group(authored_at, "1", None) + &light(authored_at + 1, "16 8 8", "1", authored),
        ),
        (
            turned_at,
            point_group(turned_at, "2", Some(TURNED))
                + &light(turned_at + 1, "504 16 8", "2", turned),
        ),
    ];
    instances.sort_by_key(|&(at, _)| at);
    let mut entities = vec![worldspawn(&[])];
    entities.extend(instances.into_iter().map(|(_, text)| text));
    map(&entities)
}

/// O9: a facing key one instance lacks reads as unturned there, whichever
/// instance comes first. A light facing yaw 0 with no `mangle`, turned a
/// quarter, faces yaw 90: `mangle` "90 0 0".
#[test]
fn linked_point_only_absent_facing_key_proves_in_either_file_order() {
    for turned_first in [false, true] {
        let text = lit_lamps(&[], &[("mangle", "90 0 0")], turned_first);
        assert!(proves(&text), "turned first: {turned_first}: {text}");
        let bench = Bench::new(&text);
        ok(&bench.run("set", &["light@16,8,8", "light=200"]));
        assert_eq!(
            values(&bench.text(), "light", "light"),
            some(&["200", "200"]),
            "turned first: {turned_first}"
        );
    }
    // A copy facing elsewhere still refuses, in either order.
    for turned_first in [false, true] {
        let text = lit_lamps(&[], &[("mangle", "180 0 0")], turned_first);
        assert!(!proves(&text), "turned first: {turned_first}: {text}");
    }
}

/// A light's `angle` holds a yaw only, so its -1 is 359: the turned copy's
/// 89 carries back to 359 and proves. A class that reads -1 as up keeps
/// refusing (`linked_point_only_up_angle_matches_only_up`).
#[test]
fn linked_point_only_light_angle_minus_one_is_a_yaw() {
    for turned_first in [false, true] {
        let text = lit_lamps(&[("angle", "-1")], &[("angle", "89")], turned_first);
        assert!(proves(&text), "turned first: {turned_first}: {text}");
    }
}

/// A brush moved inside a linked instance: each copy's faces take the moved
/// face carried into the copy's frame with texture lock, as TrenchBroom's
/// sync writes them. In the quarter-turned instance that is what the copy's
/// own move wrote; in the mirrored one each Valve 220 rotation field is the
/// carried source's, where the copy's own move turned it by the angle from
/// its own `u` to `v`, half a turn away. A face edit after it flags no
/// copy.
#[test]
fn linked_move_carries_the_moved_face_into_each_copy() {
    use glam::{DMat3, DVec3};

    use crate::map::document::Face;
    use crate::map::edit::{transform, uv};
    use crate::map::geometry::Plane;
    use crate::map::merge_brushes::linked::Motion;
    use crate::map::query::diff::textures::TextureSizes;

    let bench = Bench::new(&rooms([&[]; 3]));
    // Every copy face takes the source's carried, its rotation field too, so
    // the instances start as a sync leaves them.
    ok(&bench.run("retexture", &["brush[0,0,0..64,32,16]", "stone/b"]));
    ok(&bench.run_face("set", &["brush[0,0,0..64,32,16]", "offset=0.5,0.5"]));
    let before = parse(&bench.text());
    ok(&bench.run("move", &["brush[0,0,0..64,32,16]", "8,0,8"]));
    let text = bench.text();
    assert!(proves(&text), "{text}");
    let after = parse(&text);
    let sizes = TextureSizes::for_map(std::path::Path::new(&bench.path));
    let size = |face: &Face| sizes.size(&face.surface.texture);
    let normal = |face: &Face| Plane::from_points(&face.points).expect("a plane").normal;
    let rotation = |face: &Face| match face.surface.fields[12] {
        crate::map::document::SurfaceField::Number(value) => value,
        ref other => panic!("{other:?}"),
    };

    let source = &after.entities[1].brushes[0];
    let source_centres = transform::centres(&source.faces);
    let instances = [
        // The quarter turn, then 512 along x; the copy moves 0, 8, 8.
        (
            3,
            DMat3::from_cols(DVec3::Y, DVec3::NEG_X, DVec3::Z),
            DVec3::new(512.0, 0.0, 0.0),
            DVec3::new(0.0, 8.0, 8.0),
        ),
        // The mirror across x, then -512 along x; the copy moves -8, 0, 8.
        (
            5,
            DMat3::from_cols(DVec3::NEG_X, DVec3::Y, DVec3::Z),
            DVec3::new(-512.0, 0.0, 0.0),
            DVec3::new(-8.0, 0.0, 8.0),
        ),
    ];
    for (entity, rotation_matrix, translation, moved_by) in instances {
        let motion = Motion {
            rotation: rotation_matrix,
            translation,
        };
        let copy = &after.entities[entity].brushes[0];
        let mut own_move = before.entities[entity].brushes[0].clone();
        transform::transform_brush(&mut own_move, &Motion::shift(moved_by), |texture| {
            sizes.size(texture)
        });
        for (line, face) in source.faces.iter().enumerate() {
            let carried = uv::transform(face, source_centres[line], &motion, size(face));
            let turned_normal = rotation_matrix * normal(face);
            let find = |faces: &[Face]| -> Face {
                faces
                    .iter()
                    .find(|held| normal(held).distance(turned_normal) < 1e-9)
                    .expect("the copy's face")
                    .clone()
            };
            let held = find(&copy.faces);
            assert_eq!(held.surface, carried, "entity {entity}, face {line}");
            let own = find(&own_move.faces);
            if entity == 3 {
                let line_of = |face: &Face| crate::map::style::face_line(face, "\n");
                assert_eq!(
                    line_of(&held),
                    line_of(&own),
                    "the turned copy's face {line}"
                );
            } else {
                let turn = (rotation(&held) - rotation(&own)).rem_euclid(360.0);
                assert_eq!(turn, 180.0, "the mirrored copy's face {line}");
            }
        }
    }

    let output = bench.run_face("set", &["brush[8,0,8..72,32,24]", "scale=2,2", "--json"]);
    ok(&output);
    assert!(notes(&output).is_empty(), "{:?}", notes(&output));
    assert!(proves(&bench.text()));
}

/// A move inside a linked instance whose copy face drew its texture
/// otherwise than the moved face carried gives it the carried face whole, as a face
/// verb's carry does, and notes that copy; copies that draw alike are not
/// noted.
#[test]
fn linked_move_notes_a_copy_that_drew_differently() {
    let bench = Bench::new(&rooms([&[]; 3]));
    ok(&bench.run("retexture", &["brush[0,0,0..64,32,16]", "stone/b"]));
    // Nudge one face of the mirrored copy's u offset by a quarter texel:
    // no texture is found, so offsets wrap by 1 and a whole texel would
    // not show.
    let text = bench.text();
    let document = parse(&text);
    let line = document
        .brush_text(&document.entities[5].brushes[0])
        .lines()
        .find(|line| line.trim_start().starts_with('('))
        .expect("a face line")
        .to_string();
    let mut words: Vec<String> = line.split(' ').map(str::to_string).collect();
    let offset: f64 = words[20].parse().expect("a u offset");
    words[20] = format!("{}", offset + 0.25);
    bench.replace(&text.replacen(&line, &words.join(" "), 1));

    let output = bench.run("move", &["brush[0,0,0..64,32,16]", "8,0,8", "--json"]);
    ok(&output);
    let notes = notes(&output);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].contains(
            "this linked copy drew its texture differently from 'brush[0,0,0..64,32,16]:"
        ),
        "{notes:?}"
    );
    assert!(proves(&bench.text()), "{}", bench.text());
}
