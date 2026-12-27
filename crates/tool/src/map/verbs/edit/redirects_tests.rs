//! The report on references an edit turns to another target, and `clone`'s
//! warning over a name the build would then find twice.
//!
//! See: context/lib/testing_guide.md

use super::clone_tests::ok;
use super::refs_scope_tests::{bench, door, group, held};
use super::tests::{Bench, json};

fn is_redirect(text: &str) -> bool {
    text.contains(" now reaches ") || text.contains(" now finds ")
}

/// What `verb` says of references, notes and warnings apart.
fn said(bench: &Bench, verb: &str, args: &[&str]) -> (Vec<String>, Vec<String>) {
    let output = bench.run(verb, &[args, &["--json"]].concat());
    ok(&output);
    let report = json(&output);
    let texts = |of: &str| {
        let texts = report[of].as_array().expect("a list").iter();
        let texts = texts.map(|text| text.as_str().expect("text").to_string());
        texts.filter(|text| is_redirect(text)).collect()
    };
    (texts("notes"), texts("warnings"))
}

#[track_caller]
fn one(texts: &[String], parts: &[&str]) {
    let [text] = texts else {
        panic!("one: {texts:?}");
    };
    for part in parts {
        assert!(text.contains(part), "`{part}`: {text}");
    }
}

fn one_door() -> Vec<String> {
    [vec![group("1", "door")], door("1", 0.0)].concat()
}

/// A loose waypoint named `open`.
fn loose_open(x: f64) -> String {
    let named = [("name", "open"), ("next", "shut")];
    held("kinematic_waypoint", "loose", "", x, false, &named)
}

fn leaf(label: &str, id: &str, x: f64) -> String {
    held("kinematic_mover", label, id, x, true, &[("path", "open")])
}

#[test]
fn clone_warns_where_a_reference_finds_two() {
    for args in [
        &["group:door", "--by", "256,0,0"][..],
        &["group:door", "--by", "0,256,0", "--linked"],
    ] {
        let grouped = bench(&one_door());
        let output = grouped.run("clone", args);
        ok(&output);
        assert!(!output.stderr.contains("name `"), "{}", output.stderr);
        assert!(!is_redirect(&output.stdout), "{}", output.stdout);
        assert!(!is_redirect(&output.stderr), "{}", output.stderr);
    }

    let shut = held(
        "kinematic_waypoint",
        "shut",
        "",
        32.0,
        false,
        &[("name", "shut")],
    );
    let loose = bench(&[leaf("leaf", "", 0.0), loose_open(8.0), shut]);
    let (_, warnings) = said(&loose, "clone", &["label:loose", "--by", "0,64,0"]);
    one(
        &warnings,
        &[
            "label:leaf: path = open now finds 2 equally close",
            // The copy took its label along.
            "it reached kinematic_waypoint@8,8,8",
            "the build refuses",
            "a name of its own",
        ],
    );
    // A name nothing asks for is no one's trouble.
    let quiet = bench(&[loose_open(8.0)]);
    let (notes, warnings) = said(&quiet, "clone", &["label:loose", "--by", "0,64,0"]);
    assert_eq!((notes, warnings), (Vec::new(), Vec::new()));

    let outside = bench(&[one_door(), vec![leaf("outside", "", 512.0)]].concat());
    let args = ["group:door", "--by", "0,64,0", "--linked"];
    let (_, warnings) = said(&outside, "clone", &args);
    one(
        &warnings,
        &["label:outside: path = open now finds 2", "`unlink "],
    );
}

#[test]
fn container_verbs_report_each_redirected_reference() {
    // `put` of a nearer waypoint into the group of the door.
    let bench = bench(&[
        group("1", "door"),
        leaf("leaf", "1", 0.0),
        loose_open(8.0),
        group("2", "store"),
        held(
            "kinematic_waypoint",
            "near",
            "2",
            64.0,
            false,
            &[("name", "open")],
        ),
        held(
            "trigger_teleport",
            "gate",
            "1",
            128.0,
            true,
            &[("target", "exit")],
        ),
        held(
            "teleport_destination",
            "out",
            "",
            0.0,
            false,
            &[("name", "exit")],
        ),
        held(
            "teleport_destination",
            "in",
            "2",
            0.0,
            false,
            &[("name", "exit")],
        ),
    ]);
    let before = bench.text();
    let (notes, _) = said(&bench, "put", &["label:near", "--into", "group:door"]);
    one(
        &notes,
        &[
            "label:leaf: path = open now reaches label:near",
            "it reached label:loose before",
            "`set label:loose name=<another> --with-refs`",
            "`set label:leaf path=<another>`",
        ],
    );
    // The way out it names turns it back.
    ok(&bench.run("set", &["label:loose", "name=far", "--with-refs"]));
    ok(&bench.run("set", &["label:leaf", "path=far"]));
    let removed = bench.run("remove", &["label:loose"]);
    assert!(
        removed.stderr.contains("label:leaf: path = far"),
        "{removed:?}"
    );

    bench.replace(&before);
    let (notes, _) = said(&bench, "put", &["label:in", "--into", "group:door"]);
    one(
        &notes,
        &[
            "label:gate: target = exit now reaches label:in",
            "it reached label:out before",
        ],
    );
    // Taken out again it is loose beside the other.
    let (_, warnings) = said(&bench, "put", &["label:in", "--into", "layer#default"]);
    one(
        &warnings,
        &["label:gate: target = exit now finds 2 equally close"],
    );
}

#[test]
fn an_added_waypoint_that_doubles_a_name_is_reported() {
    let bench = bench(&[leaf("leaf", "", 0.0), loose_open(8.0)]);
    let args = [
        "kinematic_waypoint",
        "name=open",
        "label=second",
        "--origin",
        "64,0,0",
    ];
    let (_, warnings) = said(&bench, "add", &args);
    one(
        &warnings,
        &[
            "label:leaf: path = open now finds 2 equally close, label:loose, label:second",
            "it reached label:loose before",
            "`set label:second name=<another> --with-refs`",
        ],
    );
    let (notes, _) = said(
        &bench,
        "set",
        &["label:second", "name=other", "--with-refs"],
    );
    one(&notes, &["label:leaf: path = open now reaches label:loose"]);
}

#[test]
fn a_scoped_switch_taken_from_its_door_is_reported() {
    let scoped = [("target_tag", "door"), ("target_scope", "group")];
    let tagged = [("_tags", "door")];
    let mut room = vec![
        group("1", "room"),
        held("kinematic_mover", "leaf", "1", 0.0, true, &tagged),
        held("switch", "switch", "1", 64.0, true, &scoped),
        held(
            "light",
            "lamp",
            "1",
            32.0,
            false,
            &[("_falloff_range", "64")],
        ),
    ];
    let alone = bench(&room);
    let grouped = ["label:switch", "label:lamp", "--name", "panel"];
    let (_, warnings) = said(&alone, "group", &grouped);
    one(
        &warnings,
        &[
            "label:switch: target_tag = door now reaches nothing",
            "it reached label:leaf before",
            "`put` them in one group again",
            "`unset label:switch target_scope`",
        ],
    );
    let (notes, _) = said(&alone, "ungroup", &["group:panel"]);
    assert_eq!(notes, [""; 0]);

    // Out of its group it reaches the other room's door too.
    room.push(group("2", "hall"));
    room.push(held("kinematic_mover", "other", "2", 256.0, true, &tagged));
    let two = bench(&room);
    let (notes, _) = said(&two, "ungroup", &["group:room"]);
    one(
        &notes,
        &[
            "label:switch: target_tag = door now reaches label:other too, beside label:leaf",
            "a tag of its own",
        ],
    );
    let (notes, _) = said(&two, "put", &["label:leaf", "--into", "group:hall"]);
    assert_eq!(notes, [""; 0], "with no scope, a tag reaches the whole map");
}

/// What a later line of a recipe undoes is not told.
#[test]
fn a_redirect_is_told_once_on_the_last_map() {
    let bench = bench(&[leaf("leaf", "", 0.0), loose_open(8.0)]);
    let clone = "two = clone label:loose --by 64,0,0\n";
    let undone = bench.apply(&format!("{clone}set @two name=other"), &["--dry-run"]);
    ok(&undone);
    assert!(!is_redirect(&undone.stderr), "{}", undone.stderr);
    let told = bench.apply(
        &format!("{clone}set @two message=hi --undeclared"),
        &["--dry-run"],
    );
    ok(&told);
    assert_eq!(
        told.stderr.matches(" now finds 2").count(),
        1,
        "{}",
        told.stderr
    );
    // So of a reference and its target that lines of the recipe made.
    let made = "\
add kinematic_waypoint name=slot label=slot next=stop --origin 0,64,0
add kinematic_waypoint name=stop label=stop --origin 0,96,0
clone label:stop --by 0,64,0
";
    let told = bench.apply(made, &["--dry-run"]);
    ok(&told);
    let warned = "label:slot: next = stop now finds 2 equally close";
    assert!(told.stderr.contains(warned), "{}", told.stderr);
}
