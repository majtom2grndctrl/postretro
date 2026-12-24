//! A project's own FGDs as a caller of the edit verbs sees them: the keys,
//! values and facing of its classes, which declaration stands, and a file
//! the tool cannot read.
//!
//! See: context/lib/testing_guide.md

use super::link_fixture::{mirror_across, quarter, rooms};
use super::linked_tests::proves;
use super::new_face_tests::project;
use super::tests::{Bench, json};
use super::turn_tests::{ok, point, refuses, value};
use crate::map::output::Output;
use crate::map::test_maps::{entity, map, plain, worldspawn};

/// Make the bench's folder a project that lists `files` in order, each a
/// path and its text.
fn defining(bench: &Bench, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = bench.folder().join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
        std::fs::write(path, text).expect("an FGD writes");
    }
    let paths: Vec<&str> = files.iter().map(|(path, _)| *path).collect();
    listing(bench, &paths);
}

fn listing(bench: &Bench, paths: &[&str]) {
    project(bench, &format!("[trenchbroom]\ndefinitions = {paths:?}\n"));
}

fn warnings(output: &Output) -> Vec<String> {
    ok(output);
    let report = json(output);
    let warnings = report["warnings"].as_array().expect("warnings").iter();
    warnings
        .map(|warning| warning.as_str().expect("text").to_string())
        .collect()
}

/// A point class on an engine base and a brush class of its own.
const GAME: &str = "\
@PointClass base(MapLabel) size(-8 -8 -8, 8 8 8) = sconce : \"Wall sconce\"
[
    glow(integer) : \"Glow\" : 5
    tint(color255) : \"Tint\"
    flicker(float) : \"Flicker\"
    facing(target_destination) : \"Faces\"
    angles(angles) : \"Facing\"
]
@SolidClass base(MapLabel) = vault_door : \"Vault door\" [ speed(float) : \"Speed\" ]
";

fn sconces() -> String {
    map(&[
        worldspawn(&[plain([256.0; 3], [272.0; 3])]),
        point(1, "sconce", "64 0 0", &[("angles", "0 30 0")]),
    ])
}

#[test]
fn a_project_class_has_its_own_keys_and_facing() {
    let bench = Bench::new(&sconces());
    defining(&bench, &[("tools/game.fgd", GAME)]);

    let written = [
        "sconce",
        "label=lamp",
        "glow=7",
        "tint=255 200 0",
        "--origin",
        "0,0,64",
        "--json",
    ];
    assert_eq!(warnings(&bench.run("add", &written)), [""; 0]);
    let brush = ["vault_door", "speed=2.5", "brush[256,256,256..272,272,272]"];
    // Taken from worldspawn, which may hold none.
    ok(&bench.run("add", &brush));
    assert_eq!(
        warnings(&bench.run("set", &["label:lamp", "glow*=1.5", "flicker=0.5", "--json"])),
        [""; 0]
    );
    let text = bench.text();
    for line in [
        "\"glow\" \"11\"",
        "\"flicker\" \"0.5\"",
        "\"speed\" \"2.5\"",
    ] {
        assert!(text.contains(line), "{line}: {text}");
    }

    for (args, says) in [
        (
            &["label:lamp", "glwo=3"][..],
            &["`sconce` declares no key `glwo`", "did you mean `glow`"][..],
        ),
        (&["label:lamp", "glow=2.5"], &["glow takes a whole number"]),
        (&["label:lamp", "tint=1 2"], &["tint takes three"]),
    ] {
        refuses(&bench, "set", args, says);
    }
    for (args, says) in [
        (
            &["sconce", "glwo=3", "--origin", "0,0,0"],
            "declares no key",
        ),
        (&["sconce", "glow=x", "--origin", "0,0,0"], "a whole number"),
    ] {
        refuses(&bench, "add", args, &[says]);
    }
    refuses(&bench, "add", &["sconce"], &["sconce is a point class"]);
    ok(&bench.run("set", &["label:lamp", "glwo=3", "--undeclared"]));
    let close = bench.run("add", &["scnoce", "--origin", "0,0,0", "--dry-run"]);
    ok(&close);
    for says in [
        "class `scnoce` is not in the engine FGD or the project's",
        "did you mean `sconce`",
    ] {
        assert!(close.stderr.contains(says), "{says}: {}", close.stderr);
    }

    ok(&bench.run("rotate", &["sconce@64,0,0", "90"]));
    assert_eq!(
        value(&bench.text(), 1, "angles").as_deref(),
        Some("-0 120 0")
    );
    ok(&bench.run("mirror", &["sconce@64,0,0", "y"]));
    assert_eq!(
        value(&bench.text(), 1, "angles").as_deref(),
        Some("-0 240 0")
    );

    // The same map outside the project.
    let outside = Bench::new(&sconces());
    let output = outside.run("set", &["sconce@64,0,0", "glwo=x"]);
    ok(&output);
    let says = "class `sconce` is not in the engine FGD; its keys are not checked";
    assert!(output.stderr.contains(says), "{}", output.stderr);
    for (verb, by) in [("rotate", "90"), ("mirror", "x")] {
        let says = "class `sconce` is not in the engine FGD, so how TrenchBroom turns";
        refuses(&outside, verb, &["sconce@64,0,0", by], &[says]);
    }
}

/// A light that names its target points at it, so TrenchBroom leaves its
/// `angles` alone; without the target they turn.
#[test]
fn a_project_light_that_names_a_target_keeps_its_angles() {
    let spot = "@PointClass = light_beam [ aim(target_destination) : \"Aim\" angles(angles) ]\n";
    for (keys, angles) in [
        (&[("angles", "0 30 0")][..], "-0 120 0"),
        (&[("angles", "0 30 0"), ("aim", "altar")], "0 30 0"),
    ] {
        let bench = Bench::new(&map(&[
            worldspawn(&[]),
            point(1, "light_beam", "0 0 0", keys),
        ]));
        defining(&bench, &[("game.fgd", spot)]);
        ok(&bench.run("rotate", &["light_beam@0,0,0", "90"]));
        assert_eq!(value(&bench.text(), 1, "angles").as_deref(), Some(angles));
    }
}

#[test]
fn the_last_declaration_wins() {
    let text = map(&[
        worldspawn(&[]),
        point(1, "player_spawn", "0 0 40", &[("angle", "30")]),
    ]);
    let red = "@PointClass size(-8 -8 0, 8 8 16) = player_spawn [ team(integer) : \"Team\" ]\n";
    let blue = "@PointClass size(-8 -8 0, 8 8 64) = player_spawn [ squad(string) : \"Squad\" ]\n";
    let (red, blue) = (("tools/red.fgd", red), ("tools/blue.fgd", blue));
    // Mirrored across z = 0, a box from the origin up lands under it.
    for (files, takes, lacks, lands) in [
        (&[][..], "entity_class=scout", "team=1", "0 0 -48"),
        (&[red], "team=1", "entity_class=scout", "0 0 -56"),
        (&[blue, red], "team=1", "squad=a", "0 0 -56"),
        (&[red, blue], "squad=a", "team=1", "0 0 -104"),
    ] {
        let bench = Bench::new(&text);
        defining(&bench, files);
        refuses(
            &bench,
            "set",
            &["player_spawn@0,0,40", lacks],
            &["declares no key"],
        );
        let output = bench.run("set", &["player_spawn@0,0,40", takes, "--json"]);
        assert_eq!(warnings(&output), [""; 0]);
        ok(&bench.run("mirror", &["player_spawn@0,0,40", "z", "--about", "0"]));
        assert_eq!(value(&bench.text(), 1, "origin").as_deref(), Some(lands));
    }
}

/// One name for a point and a brush class: an entity with brushes is of the
/// brush class.
#[test]
fn a_point_and_a_brush_class_of_one_name_each_check_their_own() {
    let both = "\
@SolidClass = hatch [ hinge(string) : \"Hinge\" ]
@PointClass = hatch [ rung(integer) : \"Rung\" ]
";
    let bench = Bench::new(&map(&[
        worldspawn(&[plain([0.0; 3], [16.0; 3]), plain([64.0; 3], [80.0; 3])]),
        entity(
            1,
            &[("classname", "hatch"), ("label", "lid")],
            &[plain([128.0; 3], [144.0; 3])],
        ),
    ]));
    defining(&bench, &[("game.fgd", both)]);
    ok(&bench.run("set", &["label:lid", "hinge=left"]));
    refuses(&bench, "set", &["label:lid", "rung=1"], &["no key `rung`"]);
    ok(&bench.run("add", &["hatch", "rung=1", "--origin", "0,0,64"]));
    ok(&bench.run("add", &["hatch", "hinge=up", "brush[0,0,0..16,16,16]"]));
    refuses(
        &bench,
        "add",
        &["hatch", "hinge=up", "--origin", "0,0,96"],
        &["no key `hinge`"],
    );
}

#[test]
fn an_unreadable_definition_file_warns() {
    let sound = "@PointClass base(MapLabel) = torch [ heat(integer) : \"Heat\" ]\n";
    let cases: [(&[u8], &str); 5] = [
        (
            b"@PointClass = sconce : \"Sconce\"\n[\n    glow(integer : \"Glow\"\n]\n",
            "tools/broken.fgd: line 3: expected `)`",
        ),
        (
            b"// ours\n@include \"more.fgd\"\n",
            "tools/broken.fgd: line 2: `@include`",
        ),
        (b"// caf\xe9\n", "tools/broken.fgd: line 1: not UTF-8 text"),
        (
            b"\n@PointClass base(Gone) = sconce []\n",
            "tools/broken.fgd: line 2: `sconce` is based on `Gone`, which no FGD the tool read \
             declares",
        ),
        (
            b"",
            "tools/broken.fgd: cannot read this file, which `[trenchbroom] definitions` lists",
        ),
    ];
    for (broken, says) in cases {
        let bench = Bench::new(&sconces());
        defining(
            &bench,
            &[("tools/broken.fgd", ""), ("tools/sound.fgd", sound)],
        );
        let path = bench.folder().join("tools/broken.fgd");
        if broken.is_empty() {
            std::fs::remove_file(path).expect("it goes");
        } else {
            std::fs::write(path, broken).expect("it writes");
        }

        // Its class stays unchecked, and the edit writes.
        let output = bench.run("set", &["sconce@64,0,0", "glow=dim", "--json"]);
        let warned = warnings(&output);
        assert_eq!(warned.len(), 2, "{warned:?}");
        assert!(
            warned[0].starts_with(&format!("warning: {says}")),
            "{warned:?}"
        );
        assert!(warned[1].contains("its keys are not checked"), "{warned:?}");
        assert!(bench.text().contains("\"glow\" \"dim\""));
        // A refusal prints no warnings, so it says why itself.
        refuses(&bench, "rotate", &["sconce@64,0,0", "90"], &[says]);

        // The other file's classes and the engine's stand, and a recipe says
        // the fault once, of no line.
        for class in ["torch", "player_spawn"] {
            let args = [class, "nothing=1", "--origin", "0,0,0"];
            let mut expected = vec!["declares no key `nothing`"];
            // A whole file unread may declare any class otherwise.
            if !says.contains("based on") {
                expected.push(says);
            }
            refuses(&bench, "add", &args, &expected);
        }
        let output = bench.apply(
            "add torch heat=3 --origin 0,0,0\nadd torch heat=4 --origin 0,0,64\n",
            &["--json"],
        );
        let warned = warnings(&output);
        assert_eq!(warned.len(), 1, "{warned:?}");
        assert!(
            warned[0].starts_with(&format!("warning: {says}")),
            "{warned:?}"
        );
    }
}

/// `rename-texture` asks nothing of a class, and reads no FGD.
#[test]
fn rename_texture_says_nothing_of_a_definition_file() {
    let bench = Bench::new(&sconces());
    listing(&bench, &["missing.fgd", "missing.fgd"]);
    let words = ["wall", "metal/a", &bench.path].map(str::to_string);
    let output = bench.run_words("rename-texture", &words);
    ok(&output);
    assert!(!output.stderr.contains("missing.fgd"), "{}", output.stderr);
    // Any other edit says it, once for a file listed twice.
    let output = bench.run(
        "set",
        &["worldspawn", "message=hall", "--undeclared", "--json"],
    );
    assert_eq!(warnings(&output).len(), 1);
}

/// A class with the engine `player_spawn`'s box, off its origin by 4 along z.
const HERO: &str = "\
@PointClass base(MapLabel) size(-16 -16 -24, 16 16 32) = hero_spawn [ angle(angle) : \"Yaw\" ]
";

/// An edit in a linked copy lands in every other, a point entity of a project
/// class carried by its own box: by the proof, by `add`, by a turn, and by the
/// exact motion a geometry verb asks for.
#[test]
fn a_project_class_is_carried_into_every_linked_copy() {
    let floor = plain([0.0; 3], [64.0, 32.0, 16.0]);
    let before = rooms(
        &[floor],
        &[("player_spawn", "16 8 40")],
        &[quarter(), mirror_across(2, -64.0)],
        &[],
    )
    .replace("player_spawn", "hero_spawn");
    let engine = |text: &str| text.replace("hero_spawn", "player_spawn");
    let bench = Bench::new(&before);
    let push = ["brush[0,0,0..64,32,16]:+x", "16"];
    refuses(&bench, "push", &push, &["link:room"]);

    defining(&bench, &[("game.fgd", HERO)]);
    ok(&bench.run("push", &push));
    assert!(proves(&engine(&bench.text())), "{}", bench.text());
    ok(&bench.run("rotate", &["hero_spawn@16,8,40", "90"]));
    assert!(proves(&engine(&bench.text())), "{}", bench.text());
    ok(&bench.run("set", &["hero_spawn@16,8,40", "angle=45"]));
    assert!(proves(&engine(&bench.text())), "{}", bench.text());
    let add = ["hero_spawn", "angle=30", "--origin", "8,8,40"];
    ok(&bench.run("add", &[&add[..], &["--into", "group#1"]].concat()));
    let after = bench.text();
    assert_eq!(after.matches("\"hero_spawn\"").count(), 6, "{after}");
    assert!(proves(&engine(&after)), "{after}");
}

/// Whether copies differ is unknown while the class they hold is unread, so
/// the refusal says so and parts nothing: the repaired FGD proves them.
#[test]
fn a_link_that_holds_an_unread_class_says_so() {
    let before = rooms(
        &[plain([0.0; 3], [64.0, 32.0, 16.0])],
        &[("player_spawn", "16 8 40")],
        &[quarter()],
        &[],
    )
    .replace("player_spawn", "hero_spawn");
    let bench = Bench::new(&before);
    let push = ["brush[0,0,0..64,32,16]:+x", "16"];
    let broken = HERO.replacen("base(", "base(Gone, ", 1);
    assert_ne!(broken, HERO);
    defining(&bench, &[("game.fgd", &broken)]);
    let says = ["link:room", "game.fgd: line 1: ", "`Gone`", "repair that"];
    refuses(&bench, "push", &push, &says);
    let output = bench.run("push", &push);
    assert!(!output.stderr.contains("unlink"), "{}", output.stderr);

    defining(&bench, &[("game.fgd", HERO)]);
    ok(&bench.run("push", &push));
}

/// A refusal over a class says which declaration was left out, where that
/// one would have made the edit legal.
#[test]
fn a_refusal_names_the_declaration_the_tool_goes_on_without() {
    let bench = Bench::new(&sconces());
    let game = "@PointClass = door [ at(string) ]\n\
                @SolidClass base(Gone) = door []\n\
                @BaseClass base(Lost) = MapLabel [ team(integer) ]\n";
    defining(&bench, &[("game.fgd", game)]);
    let brush = "brush[256,256,256..272,272,272]";
    refuses(
        &bench,
        "add",
        &["door", brush],
        &["is a point class", "`Gone`"],
    );
    let add = ["player_spawn", "team=1", "--origin", "0,0,0"];
    refuses(&bench, "add", &add, &["declares no key `team`", "`Lost`"]);
}

/// A pivot counts a point entity by its class's box.
#[test]
fn a_default_pivot_measures_a_project_classs_box() {
    let bench = Bench::new(&map(&[
        worldspawn(&[]),
        point(1, "hero_spawn", "0 0 40", &[("angle", "30")]),
    ]));
    defining(&bench, &[("game.fgd", HERO)]);
    let output = bench.run("mirror", &["hero_spawn@0,0,40", "z", "--grid", "8"]);
    ok(&output);
    assert!(output.stdout.contains("across z = 44"), "{}", output.stdout);
}
