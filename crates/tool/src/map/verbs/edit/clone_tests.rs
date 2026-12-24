//! `clone` outside linked groups, as a caller sees it.
//!
//! See: context/lib/testing_guide.md

use super::tests::{Bench, json};
use crate::map::document::Document;
use crate::map::output::Output;
use crate::map::style::face_line;
use crate::map::test_maps::{entity, map, parse, plain, worldspawn};

fn light(number: usize, origin: &str, extra: &[(&str, &str)]) -> String {
    let mut keys = vec![
        ("classname", "light"),
        ("origin", origin),
        ("_falloff_range", "256"),
    ];
    keys.extend_from_slice(extra);
    entity(number, &keys, &[])
}

fn group(number: usize, id: &str, extra: &[(&str, &str)], brushes: &[String]) -> String {
    let mut keys = vec![
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", "kit"),
        ("_tb_id", id),
    ];
    keys.extend_from_slice(extra);
    entity(number, &keys, brushes)
}

fn region(number: usize, keys: &[(&str, &str)], brushes: &[String]) -> String {
    let mut all = vec![("classname", "map_region")];
    all.extend_from_slice(keys);
    entity(number, &all, brushes)
}

fn room() -> String {
    worldspawn(&[plain([0.0; 3], [64.0; 3])])
}

pub(super) fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

/// `clone` with `args` refuses, says each of `says` and writes nothing, and
/// refuses in the same words under `--dry-run`.
pub(super) fn refuses(bench: &Bench, args: &[&str], says: &[&str]) {
    let before = bench.text();
    let output = bench.run("clone", args);
    assert_eq!(output.code, 1, "{args:?}: {output:?}");
    assert_eq!(bench.text(), before, "{args:?} wrote");
    for text in says {
        assert!(
            output.stderr.contains(text),
            "`{text}` for {args:?}: {}",
            output.stderr
        );
    }
    let dry = bench.run("clone", &[args, &["--dry-run"]].concat());
    assert_eq!(dry.stderr, output.stderr, "{args:?} under --dry-run");
}

/// The values `key` holds on each `classname` entity, in file order.
pub(super) fn values(text: &str, classname: &str, key: &str) -> Vec<String> {
    parse(text)
        .entities
        .iter()
        .filter(|entity| entity.classname() == classname)
        .map(|entity| entity.property(key).unwrap_or("-").to_string())
        .collect()
}

fn lines(document: &Document, entity: usize, brush: usize) -> Vec<String> {
    document.entities[entity].brushes[brush]
        .faces
        .iter()
        .map(|face| face_line(face, "\n"))
        .collect()
}

/// The `new` descriptors under `list` of a run's JSON report.
pub(super) fn listed(output: &Output, list: &str) -> Vec<String> {
    json(output)[list]
        .as_array()
        .expect("a list")
        .iter()
        .map(|entry| entry["new"].as_str().expect("a descriptor").to_string())
        .collect()
}

#[test]
fn clone_writes_a_row_of_lights_and_warns_once() {
    let sconce = [("label", "sconce"), ("light", "300"), ("_tb_layer", "7")];
    let layer = entity(
        2,
        &[
            ("classname", "func_group"),
            ("_tb_type", "_tb_layer"),
            ("_tb_name", "lamps"),
            ("_tb_id", "7"),
        ],
        &[],
    );
    let bench = Bench::new(&map(&[room(), light(1, "8 16 24.5", &sconce), layer]));
    let args = ["label:sconce", "--by", "128,0,0", "--count", "7"];
    let output = bench.run("clone", &args);
    ok(&output);
    let after = bench.text();
    let origins: Vec<String> = (0..8).map(|i| format!("{} 16 24.5", 8 + 128 * i)).collect();
    assert_eq!(values(&after, "light", "origin"), origins);
    let document = parse(&after);
    let lights: Vec<_> = document
        .entities
        .iter()
        .filter(|entity| entity.classname() == "light")
        .map(|entity| {
            let keys = entity.properties.iter();
            keys.filter(|(key, _)| key != "origin").collect::<Vec<_>>()
        })
        .collect();
    assert!(lights.iter().all(|keys| keys == &lights[0]), "{after}");
    assert_eq!(output.stderr.matches("label `sconce`").count(), 1);
    // The file's entity numbers run on through the copies.
    for number in 0..document.entities.len() {
        assert!(after.contains(&format!("// entity {number}\n")), "{after}");
    }
}

/// The arguments are read before the map.
#[test]
fn clone_count_arguments() {
    let before = map(&[room(), light(1, "0 0 128", &[])]);
    let bench = Bench::new(&before);
    let one = |count: &str| {
        let args = ["light@0,0,128", "--by", "8,0,0", "--count", count];
        bench.run("clone", &args)
    };
    for count in ["0", "-1", "2.5", "x"] {
        let output = one(count);
        assert_eq!(output.code, 2, "{count}: {output:?}");
        assert!(output.stderr.contains(&format!("`{count}`")), "{output:?}");
    }
    for args in [
        &["light@0,0,128"][..],
        &["light@0,0,128", "--by", "8,0"],
        &["--by", "8,0,0"],
    ] {
        assert_eq!(bench.run("clone", args).code, 2, "{args:?}");
    }
    assert_eq!(bench.text(), before);

    ok(&one("1"));
    let counted = bench.text();
    bench.replace(&before);
    ok(&bench.run("clone", &["light@0,0,128", "--by", "8,0,0"]));
    assert_eq!(bench.text(), counted);
}

#[test]
fn clone_onto_its_source_refuses() {
    let bench = Bench::new(&map(&[
        room(),
        light(1, "0 0 128", &[]),
        group(2, "1", &[], &[plain([256.0; 3], [320.0; 3])]),
    ]));
    for source in [
        "light@0,0,128",
        "brush[0,0,0..64,64,64]",
        "brush[256,256,256..320,320,320]",
        "group#1",
    ] {
        let says = [&format!("copy 1 of {source} "), "duplicate"].map(|text| text.to_string());
        let output = bench.run("clone", &[source, "--by", "0,0,0"]);
        assert_eq!(output.code, 1, "{output:?}");
        let said = output.stderr.replace('\'', "");
        assert!(said.contains(&says[0]) && said.contains(&says[1]), "{said}");
        let twice = said.matches(source).count();
        assert_eq!(twice, 2, "the source is what it lands on: {said}");
    }
}

/// The member goes inside the group's copy, never beside it as well.
#[test]
fn clone_of_a_group_and_its_member_copies_the_member_once() {
    let bench = Bench::new(&map(&[
        room(),
        group(1, "2", &[], &[]),
        group(
            2,
            "1",
            &[("_tb_group", "2")],
            &[plain([256.0; 3], [320.0; 3])],
        ),
        light(3, "288 288 400", &[("_tb_group", "1")]),
    ]));
    // The inner group, inside the outer one, and the light in it.
    ok(&bench.run("clone", &["--all", "members:kit", "--by", "0,512,0"]));
    let after = bench.text();
    let of = |class: &str, key: &str| values(&after, class, key);
    assert_eq!(of("func_group", "_tb_id"), ["2", "1", "3"], "{after}");
    assert_eq!(of("func_group", "_tb_group"), ["-", "2", "2"]);
    assert_eq!(of("light", "origin"), ["288 288 400", "288 800 400"]);
    assert_eq!(of("light", "_tb_group"), ["1", "3"]);
    assert_eq!(parse(&after).brush_count(), 3);
}

#[test]
fn clone_readdresses_a_labelled_source() {
    let bench = Bench::new(&map(&[
        room(),
        light(1, "0 0 128", &[("label", "hall_sconce_1")]),
    ]));
    let args = ["label:hall_sconce_1", "--by", "128,0,0", "--json"];
    let output = bench.run("clone", &args);
    ok(&output);
    let changed = &json(&output)["changed"][0];
    assert_eq!(changed["old"], "label:hall_sconce_1");
    assert_eq!(changed["readdressed"], true);
    let now = changed["new"].as_str().expect("a descriptor");
    assert_eq!(now, "light@0,0,128");
    ok(&bench.run("set", &[now, "light=77"]));
    assert_eq!(values(&bench.text(), "light", "light"), ["77", "-"]);
}

#[test]
fn a_literal_wildcard_label_selects_its_copies() {
    let bench = Bench::new(&map(&[
        room(),
        light(1, "0 0 128", &[("label", "lamp*")]),
        light(2, "0 0 256", &[("label", "lamp_red")]),
    ]));
    ok(&bench.run("clone", &["label:lamp*", "--by", "128,0,0", "--count", "2"]));
    let several = bench.run("set", &["label:lamp*", "light=77"]);
    assert_ne!(several.code, 0, "{several:?}");
    ok(&bench.run("set", &["label:lamp*", "--all", "light=77"]));
    let after = bench.text();
    let labels = values(&after, "light", "label");
    let lit = values(&after, "light", "light");
    assert_eq!(labels.len(), 4);
    for (label, light) in labels.iter().zip(&lit) {
        assert_eq!(light == "77", label == "lamp*", "{after}");
    }
}

/// A layer's id counts towards the next; a link id two groups
/// hold stays, one a single group holds or none is replaced.
#[test]
fn clone_renews_group_ids_as_duplicate_does() {
    let layer = entity(
        1,
        &[
            ("classname", "func_group"),
            ("_tb_type", "_tb_layer"),
            ("_tb_name", "walls"),
            ("_tb_id", "40"),
        ],
        &[],
    );
    let own = "6ba7b810-9dad-41d1-80b4-00c04fd430c8";
    let before = map(&[
        room(),
        layer,
        group(
            2,
            "3",
            &[("_tb_layer", "40"), ("_tb_linked_group_id", own)],
            &[],
        ),
        group(
            3,
            "5",
            &[("_tb_group", "3")],
            &[plain([256.0; 3], [320.0; 3])],
        ),
        light(4, "288 288 400", &[("_tb_group", "5")]),
        light(5, "288 288 432", &[("_tb_group", "3")]),
    ]);
    let bench = Bench::new(&before);
    let args = ["group#3", "--by", "0,512,0", "--count", "2"];
    let dry = bench.run("clone", &[&args[..], &["--dry-run", "--json"]].concat());
    ok(&dry);
    let output = bench.run("clone", &[&args[..], &["--json"]].concat());
    ok(&output);
    assert_eq!(json(&dry)["added"], json(&output)["added"]);

    let after = bench.text();
    // A dry run names no link id, so two runs on one text stand for it.
    let again = Bench::new(&before);
    ok(&again.run("clone", &args));
    assert_eq!(again.text(), after);
    // Nested first, then the group that holds it.
    let ids = values(&after, "func_group", "_tb_id");
    assert_eq!(ids, ["40", "3", "5", "42", "41", "44", "43"], "{after}");
    let parents = values(&after, "func_group", "_tb_group");
    assert_eq!(parents, ["-", "-", "3", "-", "42", "-", "44"]);
    let layers = values(&after, "func_group", "_tb_layer");
    assert_eq!(layers, ["-", "40", "-", "40", "-", "40", "-"]);
    let holders = values(&after, "light", "_tb_group");
    assert_eq!(holders, ["5", "3", "41", "42", "43", "44"]);

    let links = values(&after, "func_group", "_tb_linked_group_id");
    assert_eq!(links[1], own);
    let minted = &links[3..];
    for id in minted {
        let parts: Vec<&str> = id.split('-').collect();
        let sizes: Vec<usize> = parts.iter().map(|part| part.len()).collect();
        assert_eq!(sizes, [8, 4, 4, 4, 12], "{id}");
        let hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
        assert!(parts.concat().chars().all(hex), "{id}");
        assert!(parts[2].starts_with('4'), "a version 4 id: {id}");
        assert!(parts[3].starts_with(['8', '9', 'a', 'b']), "{id}");
    }
    let mut unique = minted.to_vec();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), 4, "{minted:?}");
}

/// Only the copy's place is tested.
#[test]
fn clone_locks_where_copies_land() {
    let vault = region(
        2,
        &[("name", "vault"), ("locked", "1")],
        &[plain([512.0, 0.0, 0.0], [768.0; 3])],
    );
    let before = map(&[room(), light(1, "600 64 64", &[]), vault]);
    let bench = Bench::new(&before);
    let output = bench.run("clone", &["light@600,64,64", "--by", "-512,0,0"]);
    ok(&output);
    assert!(!output.stdout.contains("vault"), "{output:?}");

    bench.replace(&before);
    let into = ["light@600,64,64", "--by", "-512,0,0", "--count", "2"];
    ok(&bench.run("clone", &into));
    let into = ["light@88,64,64", "--by", "248,0,0", "--count", "3"];
    refuses(
        &bench,
        &into,
        &["copy 2 of ", "would land into locked region `vault`"],
    );
    let forced = bench.run("clone", &[&into[..], &["--force-lock"]].concat());
    ok(&forced);
    assert!(forced.stdout.contains("copy 2 of "), "{forced:?}");
    assert!(!forced.stdout.contains("copy 1 of "), "{forced:?}");

    // A brush, into it from outside.
    bench.replace(&before);
    let brush = ["brush[0,0,0..64,64,64]", "--by", "576,0,0"];
    refuses(&bench, &brush, &["vault"]);
    ok(&bench.run("clone", &[&brush[..], &["--force-lock"]].concat()));
}

/// No flag copies a locked region.
#[test]
fn clone_never_copies_a_locked_region() {
    let inside = [("_tb_group", "1")];
    let box_at = |x: f64| [plain([x, 0.0, 0.0], [x + 64.0, 64.0, 64.0])];
    let locked = |extra: &[(&'static str, &'static str)]| {
        let mut keys = vec![("locked", "1")];
        keys.extend_from_slice(extra);
        region(2, &keys, &box_at(512.0))
    };
    // The region's brushes hold none of the group's members.
    let grouped = |region: String| {
        let member = plain([1024.0; 3], [1088.0; 3]);
        map(&[room(), group(1, "1", &[], &[member]), region])
    };
    let cases = [
        (
            grouped(locked(&[("name", "vault"), inside[0]])),
            "group#1",
            "`vault`",
        ),
        (grouped(locked(&inside)), "group#1", "map_region"),
        (
            map(&[room(), locked(&[("name", "vault")])]),
            "region:vault",
            "`vault`",
        ),
        (
            map(&[room(), locked(&[("name", "vault")])]),
            "class:map_region",
            "`vault`",
        ),
    ];
    for (before, source, names) in cases {
        let bench = Bench::new(&before);
        for force in [&[][..], &["--force-lock"]] {
            let args = [&[source, "--by", "0,2048,0"][..], force].concat();
            refuses(&bench, &args, &["locked region", names]);
        }
    }

    // A note and an unlocked region copy as any entity.
    let note = entity(
        3,
        &[
            ("classname", "map_note"),
            ("origin", "0 0 128"),
            ("text", "wider door"),
            ("_tb_group", "1"),
        ],
        &[],
    );
    let open = region(2, &[("name", "hall"), inside[0]], &box_at(512.0));
    let bench = Bench::new(&map(&[room(), group(1, "1", &[], &[]), open, note]));
    ok(&bench.run("clone", &["group#1", "--by", "0,2048,0"]));
    let after = bench.text();
    assert_eq!(values(&after, "map_note", "text"), ["wider door"; 2]);
    assert_eq!(
        values(&after, "map_note", "origin"),
        ["0 0 128", "0 2048 128"]
    );
}

#[test]
fn clone_writes_moves_face_lines() {
    let bench = Bench::new(&map(&[room()]));
    let source = "brush[0,0,0..64,64,64]";
    let before = bench.text();
    ok(&bench.run("clone", &[source, "--by", "24,8,0", "--count", "2"]));
    let cloned = parse(&bench.text());
    assert_eq!(cloned.entities[0].brushes.len(), 3);
    assert_eq!(lines(&cloned, 0, 0), lines(&parse(&before), 0, 0));
    for (copy, step) in [(1, "24,8,0"), (2, "48,16,0")] {
        bench.replace(&before);
        ok(&bench.run("move", &[source, step]));
        let moved = parse(&bench.text());
        assert_eq!(lines(&cloned, 0, copy), lines(&moved, 0, 0), "copy {copy}");
    }
}

#[test]
fn clone_tests_the_grid_and_move_does_not() {
    let before = map(&[room(), light(1, "0 0 128", &[])]);
    let bench = Bench::new(&before);
    let source = "brush[0,0,0..64,64,64]";
    let half = [source, "--by", "0,0.5,0"];
    refuses(&bench, &half, &["vertex ", "off grid 1"]);
    // The first step that leaves the grid is the one named.
    refuses(&bench, &[source, "--by", "0,8,0", "--grid", "16"], &["8"]);
    ok(&bench.run("clone", &[&half[..], &["--grid", "none"]].concat()));
    bench.replace(&before);
    ok(&bench.run("move", &[source, "0,0.5,0"]));
    // A point entity has no vertex.
    ok(&bench.run("clone", &["light@0,0,128", "--by", "0,0.5,0"]));
}

#[test]
fn clone_rerun_refuses_a_stacked_copy() {
    let bench = Bench::new(&map(&[
        room(),
        light(1, "0 0 128", &[]),
        light(2, "0 1024 128", &[("light", "50")]),
    ]));
    let row = ["light@0,0,128", "--by", "128,0,0", "--count", "7"];
    ok(&bench.run("clone", &row));
    refuses(&bench, &row, &["copy 1 of ", "light@128,0,128"]);
    // Other keys, same origin: two different lights.
    ok(&bench.run("clone", &["light@0,0,128", "--by", "0,1024,0"]));

    // One light's first copy lands on the other light, and its second on the
    // other's first.
    let bench = Bench::new(&map(&[
        room(),
        light(1, "0 0 128", &[]),
        light(2, "0 64 128", &[]),
    ]));
    let meet = ["class:light", "--all", "--by", "0,64,0", "--count", "2"];
    refuses(&bench, &meet, &["duplicate"]);
}

/// A door's brush brings a door: TrenchBroom's
/// `shouldCloneParentWhenCloningNode`.
#[test]
fn a_cloned_brush_of_an_entity_brings_its_entity() {
    let leaves = [
        plain([256.0, 0.0, 0.0], [288.0, 8.0, 96.0]),
        plain([288.0, 0.0, 0.0], [320.0, 8.0, 96.0]),
    ];
    let keys = [("classname", "kinematic_mover"), ("speed", "64")];
    let bench = Bench::new(&map(&[room(), entity(1, &keys, &leaves)]));
    ok(&bench.run("clone", &["brush[256,0,0..288,8,96]", "--by", "0,256,0"]));
    let document = parse(&bench.text());
    let movers: Vec<_> = document
        .entities
        .iter()
        .filter(|entity| entity.classname() == "kinematic_mover")
        .collect();
    assert_eq!(movers.len(), 2);
    assert_eq!(movers[0].brushes.len(), 2);
    assert_eq!(movers[1].brushes.len(), 1);
    assert_eq!(movers[1].property("speed"), Some("64"));
}

#[test]
fn clone_of_a_named_region_joins_it_and_warns() {
    let hall = region(
        2,
        &[("name", "hall"), ("_tb_group", "1")],
        &[plain([256.0, 0.0, 0.0], [512.0, 256.0, 256.0])],
    );
    let bench = Bench::new(&map(&[
        room(),
        group(1, "1", &[], &[]),
        hall,
        light(3, "300 64 64", &[("_tb_group", "1")]),
    ]));
    let output = bench.run("clone", &["group#1", "--by", "0,1024,0", "--json"]);
    ok(&output);
    assert!(output.stderr.contains("named `hall` too"), "{output:?}");
    let changed = json(&output)["changed"].clone();
    let source = changed.as_array().expect("a list").iter();
    assert!(
        source.clone().any(|entry| {
            entry["readdressed"] == true && entry["old"].as_str().unwrap().contains("hall")
        }),
        "{changed}"
    );
    ok(&bench.run("set", &["in:hall", "class:light", "--all", "light=77"]));
    assert_eq!(values(&bench.text(), "light", "light"), ["77", "77"]);
    ok(&bench.run("move", &["region:hall", "0,0,8"]));
    let after = bench.text();
    assert!(after.contains("( 256 0 8 )"), "{after}");
    assert!(after.contains("( 256 1024 8 )"), "{after}");
}

#[test]
fn clone_onto_a_lights_origin_readdresses_it() {
    let bench = Bench::new(&map(&[
        room(),
        light(1, "0 0 128", &[]),
        light(2, "128 0 128", &[("light", "50")]),
    ]));
    let output = bench.run("clone", &["light@0,0,128", "--by", "128,0,0", "--json"]);
    ok(&output);
    let changed = json(&output)["changed"][0].clone();
    assert_eq!(changed["old"], "light@128,0,128", "{changed}");
    assert_eq!(changed["readdressed"], true);
    let now = changed["new"].as_str().expect("a descriptor");
    assert!(now.contains('~'), "{now}");
    ok(&bench.run("set", &[now, "light=77"]));
    let lit = values(&bench.text(), "light", "light");
    assert!(lit.contains(&"77".to_string()) && !lit.contains(&"50".to_string()));
}

#[test]
fn clone_report_descriptors_select_the_copies() {
    let bench = Bench::new(&map(&[
        room(),
        light(1, "0 0 128", &[("label", "sconce")]),
        group(2, "1", &[], &[plain([256.0; 3], [320.0; 3])]),
    ]));
    let all = ["--by", "0,512,0", "--count", "2", "--json"];
    let labelled = bench.run("clone", &[&["label:sconce"][..], &all].concat());
    ok(&labelled);
    let grouped = bench.run("clone", &[&["group#1"][..], &all].concat());
    ok(&grouped);
    let mut added = listed(&labelled, "added");
    added.extend(listed(&grouped, "added"));
    assert_eq!(added.len(), 6, "{added:?}");
    for descriptor in added {
        let output = bench.run("move", &[&descriptor, "0,0,8", "--dry-run", "--json"]);
        ok(&output);
        let moved = json(&output)["changed"].clone();
        let moved: Vec<_> = moved.as_array().expect("a list").iter().collect();
        assert_eq!(moved.len(), 1, "{descriptor}: {moved:?}");
        // A moved group is listed by what it holds.
        let old = moved[0]["old"].as_str().expect("a descriptor");
        match descriptor.as_str() {
            "group#2" => assert!(old.ends_with("brush[256,768,256..320,832,320]"), "{old}"),
            "group#3" => assert!(old.ends_with("brush[256,1280,256..320,1344,320]"), "{old}"),
            _ => assert_eq!(old, descriptor),
        }
    }
    let entries = json(&grouped)["added"].clone();
    let copy = entries.as_array().expect("a list").iter();
    let sources = copy.filter(|entry| entry["source"] == "group#1").count();
    assert_eq!(sources, 2, "{entries}");
}

#[test]
fn clone_warns_of_unsized_textures() {
    let bench = Bench::new(&map(&[room()]));
    let args = ["brush[0,0,0..64,64,64]", "--by", "96,0,0", "--count", "3"];
    let output = bench.run("clone", &args);
    ok(&output);
    let warned = output.stderr.matches("texture `wall` is not found").count();
    assert_eq!(warned, 1, "{output:?}");
    let last = lines(&parse(&bench.text()), 0, 3).concat();
    assert!(last.contains("wall [ 1 0 0 0 ]"), "wrapped by 1: {last}");
}

#[test]
fn clone_refuses_worldspawn_layers_and_faces() {
    let bench = Bench::new(&map(&[room()]));
    for source in ["worldspawn", "brush[0,0,0..64,64,64]:+z"] {
        let output = bench.run("clone", &[source, "--by", "96,0,0"]);
        assert_eq!(output.code, 1, "{output:?}");
        assert!(output.stderr.contains("cannot clone"), "{output:?}");
    }
}

// Regression: the highest id left out ids only named, so a copied group took
// the id an orphaned member still names, and with it the member.
#[test]
fn a_cloned_groups_id_adopts_no_orphan() {
    for key in ["_tb_group", "_tb_layer"] {
        let bench = Bench::new(&map(&[
            room(),
            group(1, "3", &[], &[plain([256.0; 3], [320.0; 3])]),
            light(2, "0 0 128", &[(key, "4")]),
        ]));
        ok(&bench.run("clone", &["group#3", "--by", "0,512,0"]));
        let ids = values(&bench.text(), "func_group", "_tb_id");
        assert_eq!(ids, ["3", "5"], "an orphan names 4 by {key}");
    }
}

// Regression: a group whose parents loop reads as top level, but its copy
// kept the parent it names and so nested in its source.
#[test]
fn a_clone_of_a_group_whose_parents_loop_stands_at_the_top() {
    let bench = Bench::new(&map(&[
        room(),
        group(
            1,
            "3",
            &[("_tb_group", "3")],
            &[plain([256.0; 3], [320.0; 3])],
        ),
    ]));
    ok(&bench.run("clone", &["group#3", "--by", "0,512,0"]));
    let after = bench.text();
    assert_eq!(values(&after, "func_group", "_tb_group"), ["3", "-"]);
    // The source holds its own brush and not the copy's.
    let listed = listed(
        &bench.run("remove", &["group#3", "--dry-run", "--json"]),
        "added",
    );
    assert!(listed.is_empty(), "{listed:?}");
    ok(&bench.run("remove", &["group#3"]));
    assert_eq!(values(&bench.text(), "func_group", "_tb_id"), ["4"]);
}

// Regression: two empty groups never compared as stacked.
#[test]
fn a_clone_of_an_empty_group_onto_it_refuses() {
    let bench = Bench::new(&map(&[room(), group(1, "3", &[], &[])]));
    refuses(
        &bench,
        &["group#3", "--by", "0,0,0"],
        &["copy 1 of 'group#3'", "duplicate"],
    );
}

/// Each copied brush of a door names its source, as the door does.
#[test]
fn a_cloned_brush_of_an_entity_names_its_source() {
    let leaves = [
        plain([256.0, 0.0, 0.0], [288.0, 8.0, 96.0]),
        plain([288.0, 0.0, 0.0], [320.0, 8.0, 96.0]),
        plain([320.0, 0.0, 0.0], [352.0, 8.0, 96.0]),
    ];
    let keys = [("classname", "kinematic_mover"), ("label", "door")];
    let bench = Bench::new(&map(&[room(), entity(1, &keys, &leaves)]));
    let chosen = ["brush[256,0,0..288,8,96]", "brush[288,0,0..320,8,96]"];
    // All of the leaves but the last.
    let both = "bounds:256,0,0..319,8,96";
    let args = ["--all", "kind:brush", both, "--by", "0,256,0", "--json"];
    let output = bench.run("clone", &args);
    ok(&output);
    let entries = json(&output)["added"].clone();
    let mut sources: Vec<&str> = entries
        .as_array()
        .expect("a list")
        .iter()
        .map(|entry| entry["source"].as_str().expect("a source"))
        .collect();
    sources.sort_unstable();
    assert_eq!(sources, [chosen[0], chosen[1], "label:door"], "{entries}");
}
