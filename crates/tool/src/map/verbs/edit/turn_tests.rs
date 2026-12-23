//! `rotate` and `mirror` as a caller sees them: arguments, facing,
//! the grid, locks, groups. `pivot_tests` holds the default pivots,
//! `turn_linked_tests` the linked groups, `trenchbroom_tests` the lines
//! TrenchBroom saved.
//!
//! See: context/lib/testing_guide.md

use glam::DVec3;

use super::face_carry_tests::in_mod;
use super::link_fixture::{assert_moved, mirror_across, quarter_about, turned};
use super::moves_tests::standard;
use super::tests::{Bench, json};
use crate::map::output::Output;
use crate::map::test_maps::{cuboid, entity, map, parse, plain, worldspawn};

pub(super) fn point(number: usize, class: &str, origin: &str, extra: &[(&str, &str)]) -> String {
    let mut keys = vec![("classname", class), ("origin", origin)];
    if class == "light" {
        keys.push(("_falloff_range", "256"));
    }
    keys.extend_from_slice(extra);
    entity(number, &keys, &[])
}

pub(super) fn light(number: usize, origin: &str, extra: &[(&str, &str)]) -> String {
    point(number, "light", origin, extra)
}

pub(super) fn group(number: usize, id: &str, extra: &[(&str, &str)], brushes: &[String]) -> String {
    let mut keys = vec![
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", "lamps"),
        ("_tb_id", id),
    ];
    keys.extend_from_slice(extra);
    entity(number, &keys, brushes)
}

pub(super) fn door(number: usize, extra: &[(&str, &str)], brushes: &[String]) -> String {
    let mut keys = vec![("classname", "kinematic_mover"), ("label", "door")];
    keys.extend_from_slice(extra);
    entity(number, &keys, brushes)
}

pub(super) fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

pub(super) fn refuses(bench: &Bench, verb: &str, args: &[&str], says: &[&str]) {
    let before = bench.text();
    let output = bench.run(verb, args);
    assert_eq!(output.code, 1, "{verb} {args:?}: {output:?}");
    assert_eq!(bench.text(), before, "{verb} {args:?} wrote");
    for text in says {
        assert!(
            output.stderr.contains(text),
            "`{text}` for {verb} {args:?}: {}",
            output.stderr
        );
    }
}

/// `key` of document entity `at`.
pub(super) fn value(text: &str, at: usize, key: &str) -> Option<String> {
    parse(text).entities[at].property(key).map(str::to_string)
}

pub(super) fn notes(output: &Output) -> Vec<String> {
    json(output)["notes"]
        .as_array()
        .expect("notes")
        .iter()
        .map(|note| note.as_str().expect("a note").to_string())
        .collect()
}

/// Least and greatest corner of the face points of `text`'s first
/// worldspawn brush, a box.
pub(super) fn bounds(text: &str) -> (DVec3, DVec3) {
    let document = parse(text);
    let points = document.entities[0].brushes[0]
        .faces
        .iter()
        .flat_map(|face| face.points)
        .collect::<Vec<_>>();
    // Each face of a box holds one of its corners first.
    let corners = points.iter().step_by(3);
    let low = corners.clone().copied().reduce(DVec3::min);
    let high = corners.copied().reduce(DVec3::max);
    (low.expect("points"), high.expect("points"))
}

/// A box, each face with offsets, scales or a sheared axis of its own.
fn textured_box() -> String {
    let lines = cuboid([16.0, 0.0, 0.0], [80.0, 32.0, 16.0], ["wall"; 6]);
    let mut out = String::new();
    for (at, line) in lines.lines().enumerate() {
        let line = line
            .replace(" 0 ] [", &format!(" {}.5 ] [", at + 3))
            .replace("0 1 1", ["0 1 1", "0 0.5 2", "30 1 -1"][at % 3]);
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// A box whose +x face slopes: its bottom edge reaches x 64, its top 32.
fn ramp() -> String {
    let slope = "( 64 0 0 ) ( 32 0 64 ) ( 64 32 0 ) wall [ 0 1 0 7.5 ] [ -0.4472135954999579 0 \
                 0.8944271909999159 3 ] 0 0.5 1\n";
    let mut lines: Vec<String> = plain([0.0; 3], [64.0, 32.0, 64.0])
        .lines()
        .map(|line| format!("{line}\n"))
        .collect();
    lines[5] = slope.to_string();
    lines.concat()
}

/// The two brushes above in one map, and that map in Standard format, its
/// faces turned, offset and scaled.
fn textured_maps() -> [String; 2] {
    let valve = map(&[worldspawn(&[textured_box(), ramp()])]);
    let faces = standard(&valve).replace("wall 0 0 0 1 1", "wall 5.5 -3 30 0.5 2");
    [valve, faces]
}

const RAMP: &str = "brush[0,0,0..64,32,64]";

#[test]
fn rotate_and_mirror_read_their_arguments_before_the_map() {
    let bench = Bench::new(&map(&[worldspawn(&[]), light(1, "64 0 0", &[])]));
    let before = bench.text();
    let sel = "light@64,0,0";
    let rotates: [(&[&str], &str); 8] = [
        (&[sel, "45"], "90, 180 or 270, not `45`"),
        (&[sel, "-90"], "90, 180 or 270, not `-90`"),
        (&[sel, "360"], "90, 180 or 270"),
        (&[sel], "90, 180 or 270"),
        (&["90"], "needs a selection, then"),
        (&[sel, "90", "--about", "8"], "not a point x,y,z"),
        (&[sel, "90", "--about", "1,2,x"], "`x`"),
        (&[sel, "90", "--grid", "0"], "a step above 0"),
    ];
    let mirrors: [(&[&str], &str); 4] = [
        (&[sel, "w"], "x, y or z, not `w`"),
        (&["x"], "needs a selection, then"),
        (&[sel, "x", "--about", "1,2,3"], "`1,2,3`"),
        (&[sel, "x", "--grid", "-1"], "a step above 0"),
    ];
    let runs = rotates
        .iter()
        .map(|run| ("rotate", run))
        .chain(mirrors.iter().map(|run| ("mirror", run)));
    for (verb, (args, says)) in runs {
        let mut absent = Bench::new(&before);
        absent.path = format!("{}.absent", absent.path);
        for bench in [&bench, &absent] {
            let output = bench.run(verb, args);
            assert_eq!(output.code, 2, "{verb} {args:?}: {output:?}");
            assert!(output.stderr.contains(says), "{says}: {}", output.stderr);
        }
    }
    assert_eq!(bench.text(), before);
}

#[test]
fn rotate_90_takes_plus_x_to_plus_y() {
    let before = map(&[worldspawn(&[]), light(1, "164 8 24", &[])]);
    for (turn, lands) in [
        ("90", "100 72 24"),
        ("180", "36 8 24"),
        ("270", "100 -56 24"),
    ] {
        let bench = Bench::new(&before);
        ok(&bench.run("rotate", &["light@164,8,24", turn, "--about", "100,8,0"]));
        assert_eq!(value(&bench.text(), 1, "origin").as_deref(), Some(lands));
    }
}

/// Four quarter turns, on a box and on a slope: the solid is the one read
/// and every vertex holds the texel it held.
#[test]
fn four_quarter_turns_return_a_brush() {
    for before in textured_maps() {
        for grid in ["1", "none"] {
            let (_root, bench) = in_mod(&before, &["wall"]);
            for _ in 0..4 {
                ok(&bench.run("rotate", &["--all", "kind:brush", "90", "--grid", grid]));
            }
            assert_moved((&before, 0), (&bench.text(), 0), turned(0.0, DVec3::ZERO));
        }
    }
}

/// Valve 220 keeps every vertex's texture coordinate under any motion, and
/// Standard under a quarter turn or a flip of these faces.
#[test]
fn rotate_keeps_the_projection() {
    let quarter = quarter_about(DVec3::new(8.0, -24.0, 0.0));
    let half = quarter.after(&quarter);
    for before in textured_maps() {
        for (turn, placed) in [
            ("90", quarter),
            ("180", half),
            ("270", half.after(&quarter)),
        ] {
            let (_root, bench) = in_mod(&before, &["wall"]);
            let args = ["--all", "kind:brush", turn, "--about", "8,-24,0"];
            ok(&bench.run("rotate", &args));
            assert_moved((&before, 0), (&bench.text(), 0), placed);
        }
    }
}

#[test]
fn mirror_keeps_the_projection() {
    for before in textured_maps() {
        for (axis, name) in ["x", "y", "z"].into_iter().enumerate() {
            let (_root, bench) = in_mod(&before, &["wall"]);
            let args = ["--all", "kind:brush", name, "--about", "-12"];
            ok(&bench.run("mirror", &args));
            let placed = mirror_across(axis, -12.0);
            assert_moved((&before, 0), (&bench.text(), 0), placed);
        }
    }
}

/// A light's `mangle`, a spawn's `angle`, and a class whose definition box
/// or absence of a definition decides.
#[test]
fn rotate_turns_facing_or_refuses() {
    let before = map(&[
        worldspawn(&[]),
        light(1, "0 0 0", &[("mangle", "0 -45 0")]),
        point(2, "player_spawn", "64 0 0", &[("angle", "30")]),
        point(3, "misc_thing", "128 0 0", &[("angle", "30")]),
    ]);
    for (turn, mangle, angle) in [
        ("90", "90 -45 0", "120"),
        ("180", "180 -45 0", "210"),
        ("270", "270 -45 0", "300"),
    ] {
        let bench = Bench::new(&before);
        ok(&bench.run("rotate", &["--all", "bounds:-8,-8,-8..72,8,8", turn]));
        let after = bench.text();
        let held = value(&after, 1, "mangle").expect("a mangle");
        assert_eq!(held.replace("-0", "0"), mangle);
        assert_eq!(value(&after, 2, "angle").as_deref(), Some(angle));
    }
    let bench = Bench::new(&before);
    refuses(
        &bench,
        "rotate",
        &["--all", "class:*", "kind:entity", "90"],
        &["class `misc_thing` is not in the engine FGD"],
    );
}

#[test]
fn mirror_turns_facing_or_refuses() {
    let before = map(&[
        worldspawn(&[]),
        light(1, "0 0 0", &[("mangle", "0 -45 0")]),
        point(2, "player_spawn", "64 0 0", &[("angle", "30")]),
        point(3, "misc_thing", "128 0 0", &[("angle", "30")]),
    ]);
    for (axis, mangle, angle) in [
        ("x", "180 -45 0", "150"),
        ("y", "0 -45 0", "330"),
        ("z", "0 45 180", "30"),
    ] {
        let bench = Bench::new(&before);
        ok(&bench.run("mirror", &["--all", "bounds:-8,-8,-8..72,8,8", axis]));
        let after = bench.text();
        let held = value(&after, 1, "mangle").expect("a mangle");
        assert_eq!(held.replace("-0", "0"), mangle, "mirror {axis}");
        assert_eq!(value(&after, 2, "angle").as_deref(), Some(angle));
    }
    let bench = Bench::new(&before);
    for axis in ["x", "z"] {
        refuses(
            &bench,
            "mirror",
            &["misc_thing@128,0,0", axis],
            &["misc_thing@128,0,0", "class `misc_thing` is not in"],
        );
    }
}

/// A brush entity turns its facing when all its brushes go, whole or brush
/// by brush, and keeps its `origin` key; a brush of several goes alone.
#[test]
fn a_brush_entity_turns_its_facing_only_with_all_its_brushes() {
    let brushes = [
        plain([0.0; 3], [16.0; 3]),
        plain([64.0, 0.0, 0.0], [80.0, 16.0, 16.0]),
    ];
    let keys = [("angle", "30"), ("origin", "5 6 7")];
    let before = map(&[worldspawn(&[]), door(1, &keys, &brushes)]);
    for (args, angle) in [
        (&["label:door"][..], "120"),
        (&["--all", "kind:brush"][..], "120"),
        (&["brush[0,0,0..16,16,16]"][..], "30"),
    ] {
        let bench = Bench::new(&before);
        ok(&bench.run("rotate", &[args, &["90"]].concat()));
        let after = bench.text();
        assert_eq!(
            value(&after, 1, "angle").as_deref(),
            Some(angle),
            "{args:?}"
        );
        assert_eq!(value(&after, 1, "origin").as_deref(), Some("5 6 7"));
    }
}

#[test]
fn mirror_z_carries_a_spawns_box() {
    let before = map(&[worldspawn(&[]), point(1, "player_spawn", "0 0 24", &[])]);
    let bench = Bench::new(&before);
    ok(&bench.run("mirror", &["player_spawn@0,0,24", "z", "--about", "0"]));
    let after = bench.text();
    assert_eq!(value(&after, 1, "origin").as_deref(), Some("0 0 -32"));
    // Its default plane is its box's middle: it flips in place.
    let bench = Bench::new(&before);
    ok(&bench.run("mirror", &["player_spawn@0,0,24", "z"]));
    assert_eq!(value(&bench.text(), 1, "origin").as_deref(), Some("0 0 24"));
}

#[test]
fn about_off_the_grid_refuses_and_names_the_vertex() {
    let before = map(&[worldspawn(&[plain([0.0; 3], [64.0, 32.0, 16.0])])]);
    let sel = "brush[0,0,0..64,32,16]";
    let bench = Bench::new(&before);
    let about = |verb, last, at, grid| [verb, sel, last, "--about", at, "--grid", grid];
    let says = |lands: &'static str, grid: &'static str| {
        [
            sel.to_string(),
            "vertex ".to_string(),
            format!("would land on {lands}"),
            format!("off grid {grid}"),
        ]
    };
    for (args, says) in [
        (about("rotate", "90", "0.5,0,0", "1"), says("0.5,", "1")),
        (about("rotate", "180", "4,0,0", "16"), says("8,", "16")),
        (about("mirror", "x", "0.25", "1"), says("0.5,", "1")),
        (about("mirror", "z", "4", "16"), says("0,0,8", "16")),
    ] {
        let says: Vec<&str> = says.iter().map(String::as_str).collect();
        refuses(&bench, args[0], &args[1..], &says);
    }
    // Half a unit twice over is on the grid; a quarter turn about a corner
    // of the half grid is too.
    ok(&bench.run("rotate", &[sel, "180", "--about", "0.5,0.5,0", "--dry-run"]));
    ok(&bench.run("rotate", &[sel, "90", "--about", "0.5,0.5,0", "--dry-run"]));
    ok(&bench.run(
        "rotate",
        &[sel, "90", "--about", "0.5,0,0", "--grid", "none"],
    ));
    let (low, _) = bounds(&bench.text());
    assert_eq!(low, DVec3::new(-31.5, -0.5, 0.0));

    // One vertex off the grid as read stays off it; the others are tested.
    let off = map(&[worldspawn(&[plain([0.0; 3], [64.0, 32.5, 16.0])])]);
    let sel = "brush[0,0,0..64,32.5,16]";
    let bench = Bench::new(&off);
    refuses(
        &bench,
        "rotate",
        &[sel, "90", "--about", "0,0.5,0"],
        &["vertex 0,0,0 "],
    );
    ok(&bench.run("rotate", &[sel, "90", "--about", "8,0,0"]));
}

/// Facing at every depth, a brush entity's among them; `mirror` alike.
#[test]
fn a_groups_motion_turns_every_members_facing() {
    let before = map(&[
        worldspawn(&[]),
        group(1, "1", &[], &[]),
        light(2, "0 0 0", &[("mangle", "0 -45 0"), ("_tb_group", "1")]),
        group(3, "2", &[("_tb_group", "1")], &[]),
        point(
            4,
            "player_spawn",
            "64 0 0",
            &[("angle", "30"), ("_tb_group", "2")],
        ),
        door(
            5,
            &[("angle", "30"), ("_tb_group", "2")],
            &[plain([128.0; 3], [144.0; 3])],
        ),
    ]);
    for (verb, last, mangle, angle) in [
        ("rotate", "90", "90 -45 0", "120"),
        ("mirror", "x", "180 -45 0", "150"),
        ("mirror", "z", "0 45 180", "30"),
    ] {
        let bench = Bench::new(&before);
        ok(&bench.run(verb, &["group#1", last]));
        let after = bench.text();
        let held = value(&after, 2, "mangle").expect("a mangle");
        assert_eq!(held.replace("-0", "0"), mangle, "{verb} {last}");
        for at in [4, 5] {
            assert_eq!(
                value(&after, at, "angle").as_deref(),
                Some(angle),
                "{verb} {last}"
            );
        }
    }
    let unpinned = before.replace("kinematic_mover", "func_thing");
    let bench = Bench::new(&unpinned);
    refuses(
        &bench,
        "rotate",
        &["group#1", "90"],
        &["class `func_thing`"],
    );
}

/// A map whose group `1` holds a group `2` placed at `inner`, and group `3`
/// inside that with no placement.
fn nested(inner: &str) -> String {
    let brush = |low: f64, high: [f64; 3]| [plain([low; 3], high)];
    map(&[
        worldspawn(&[]),
        group(1, "1", &[], &brush(0.0, [64.0, 32.0, 16.0])),
        group(
            2,
            "2",
            &[("_tb_transformation", inner), ("_tb_group", "1")],
            &[],
        ),
        light(3, "16 8 8", &[("_tb_group", "2")]),
        group(4, "3", &[("_tb_group", "2")], &brush(64.0, [80.0; 3])),
    ])
}

/// The three groups' `_tb_transformation` after each of four quarter turns
/// about 512,512,0.
fn four_quarter_turns(inner: &str) -> Vec<[Option<String>; 3]> {
    let bench = Bench::new(&nested(inner));
    let turned = |_| {
        ok(&bench.run("rotate", &["group#1", "90", "--about", "512,512,0"]));
        let after = bench.text();
        [1, 2, 4].map(|at| value(&after, at, "_tb_transformation"))
    };
    (0..4).map(turned).collect()
}

/// A nested group, one with a placement of its own and one with none: each
/// turn composes, and four return each key to its text or to absence.
#[test]
fn four_quarter_turns_return_every_group_transformation() {
    // A translation, a mirror, a turn as TrenchBroom writes it with float
    // residue, and 30 degrees.
    for inner in [
        "1 0 0 16 0 1 0 -8 0 0 1 4 0 0 0 1",
        "-1 0 0 128 0 1 0 256 0 0 1 0 0 0 0 1",
        "6.123233995736766e-17 -1 0 384 1 6.123233995736766e-17 0 0 0 0 1 0 0 0 0 1",
        "0.8660254037844387 -0.49999999999999994 0 296.5 0.49999999999999994 \
         0.8660254037844387 0 -23.25 0 0 1 0 0 0 0 1",
    ] {
        let texts = four_quarter_turns(inner);
        let quarter = "0 -1 0 1024 1 0 0 0 0 0 1 0 0 0 0 1";
        assert_eq!(texts[0][0].as_deref(), Some(quarter));
        assert_eq!(texts[0][2].as_deref(), Some(quarter));
        assert_ne!(texts[0][1].as_deref(), Some(inner));
        assert_eq!(texts[3], [None, Some(inner.to_string()), None]);
    }
}

/// A translation that fills a double's digits (fixture F3's) loses its last
/// ones in the turned key, where it stands beside the pivot's: a double, as
/// TrenchBroom writes the key, has no room for both. Four turns then return
/// it within that rounding, and its linear part to its text.
#[test]
fn four_quarter_turns_return_a_full_length_translation_within_rounding() {
    let inner = "0.8660254037844387 -0.49999999999999994 0 296.5743741577959 \
                 0.49999999999999994 0.8660254037844387 0 -23.42562584220407 0 0 1 0 0 0 0 1";
    let texts = four_quarter_turns(inner);
    let [None, Some(held), None] = &texts[3] else {
        panic!("{texts:?}");
    };
    for (at, (held, read)) in held.split(' ').zip(inner.split(' ')).enumerate() {
        if at % 4 == 3 {
            let gap = held.parse::<f64>().expect("a number") - read.parse::<f64>().expect("one");
            assert!(gap.abs() < 1e-12, "{held} {read}");
        } else {
            assert_eq!(held, read);
        }
    }
}

#[test]
fn mirror_composes_nested_groups() {
    let before = map(&[
        worldspawn(&[]),
        group(1, "1", &[], &[plain([0.0; 3], [64.0, 32.0, 16.0])]),
        group(
            2,
            "2",
            &[
                ("_tb_transformation", "0 -1 0 32 1 0 0 8 0 0 1 0 0 0 0 1"),
                ("_tb_group", "1"),
            ],
            &[],
        ),
        light(3, "16 8 8", &[("_tb_group", "2")]),
    ]);
    let bench = Bench::new(&before);
    ok(&bench.run("mirror", &["group#1", "x", "--about", "100"]));
    let after = bench.text();
    let placed = |at| value(&after, at, "_tb_transformation");
    assert_eq!(
        placed(1).as_deref(),
        Some("-1 0 0 200 0 1 0 0 0 0 1 0 0 0 0 1")
    );
    assert_eq!(
        placed(2).as_deref(),
        Some("0 1 0 168 1 0 0 8 0 0 1 0 0 0 0 1")
    );
    // Twice is where it was.
    ok(&bench.run("mirror", &["group#1", "x", "--about", "100"]));
    let after = bench.text();
    assert_eq!(value(&after, 1, "_tb_transformation"), None);
    assert_eq!(
        value(&after, 2, "_tb_transformation").as_deref(),
        Some("0 -1 0 32 1 0 0 8 0 0 1 0 0 0 0 1")
    );
}

#[test]
fn rigid_verbs_lock_both_places() {
    let vault = entity(
        1,
        &[
            ("classname", "map_region"),
            ("name", "vault"),
            ("locked", "1"),
        ],
        &[plain([0.0; 3], [128.0; 3])],
    );
    let before = map(&[
        worldspawn(&[plain([200.0, 0.0, 0.0], [232.0, 32.0, 32.0])]),
        vault,
        light(2, "64 64 64", &[("label", "inside"), ("angle", "30")]),
        light(3, "192 64 64", &[("label", "outside")]),
        group(4, "1", &[], &[]),
        light(5, "192 32 64", &[("_tb_group", "1")]),
    ]);
    let bench = Bench::new(&before);
    let brush = "brush[200,0,0..232,32,32]";
    let vaulted = ["locked region `vault`"];
    // Out of it, turning in place inside it, and into it.
    for (verb, args) in [
        ("rotate", &["label:inside", "180", "--about", "256,0,0"][..]),
        ("rotate", &["label:inside", "90"]),
        ("mirror", &["label:inside", "x"]),
        ("rotate", &["label:outside", "180", "--about", "128,64,0"]),
        ("mirror", &["label:outside", "x", "--about", "128"]),
        ("rotate", &["group#1", "180", "--about", "128,32,0"]),
        ("mirror", &[brush, "x", "--about", "160"]),
    ] {
        refuses(&bench, verb, args, &vaulted);
        let forced = Bench::new(&before);
        let output = forced.run(verb, &[args, &["--force-lock", "--json"]].concat());
        ok(&output);
        assert_ne!(forced.text(), before, "{verb} {args:?}");
        let flagged = notes(&output)
            .iter()
            .any(|note| note.contains("vault") && note.contains("--force-lock"));
        assert!(flagged, "{verb} {args:?}: {output:?}");
    }
    // Face contact is outside.
    ok(&bench.run("mirror", &[brush, "x", "--about", "180"]));
    // The region's own entity stays out of reach.
    refuses(
        &bench,
        "rotate",
        &["region:vault", "90", "--force-lock"],
        &["belongs to locked region `vault`"],
    );
}

#[test]
fn rigid_verbs_warn_of_unsized_textures() {
    let lines = plain([0.0; 3], [64.0; 3]);
    let before = map(&[worldspawn(&[lines])]);
    let warning =
        "texture `wall` is not found under the map's textures folder, so its offsets wrap by 1";
    for (verb, args) in [
        (
            "rotate",
            ["brush[0,0,0..64,64,64]", "90", "--about", "8.5,0.5,0"],
        ),
        ("mirror", ["brush[0,0,0..64,64,64]", "x", "--about", "4.25"]),
    ] {
        let run = |textures: &[&str]| {
            let (_root, bench) = in_mod(&before, textures);
            let output = bench.run(verb, &[&args[..], &["--grid", "none", "--json"]].concat());
            ok(&output);
            let offsets: Vec<f64> = parse(&bench.text()).entities[0].brushes[0]
                .faces
                .iter()
                .flat_map(|face| [4, 10].map(|at| face.surface.fields[at].clone()))
                .map(|field| match field {
                    crate::map::document::SurfaceField::Number(value) => value,
                    other => panic!("{other:?}"),
                })
                .collect();
            (json(&output)["warnings"].clone(), offsets)
        };
        let (warnings, unsized_offsets) = run(&[]);
        assert_eq!(warnings, serde_json::json!([warning]), "{verb}");
        let (warnings, sized) = run(&["wall"]);
        assert_eq!(warnings, serde_json::json!([]), "{verb}");
        assert!(sized.iter().any(|offset| offset.abs() > 1.0), "{sized:?}");
        for (found, missing) in sized.iter().zip(&unsized_offsets) {
            assert!(missing.abs() < 1.0, "{unsized_offsets:?}");
            assert!(
                (found - missing).fract().abs() < 1e-9,
                "{sized:?} {unsized_offsets:?}"
            );
        }
    }
}

/// A rotation field TrenchBroom could not turn is the face's fault, not the
/// motion's: the refusal names the face as read and how to clear it.
#[test]
fn rotate_refuses_a_held_rotation_naming_the_face() {
    for (rotation, says) in [
        (
            "1e39",
            "lies past the largest number TrenchBroom can hold; give it one with face align",
        ),
        ("-1e10", "lies so far below 0"),
    ] {
        let before = map(&[worldspawn(&[plain([0.0; 3], [64.0; 3])])]).replace(
            "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
            &format!("wall [ 1 0 0 0 ] [ 0 -1 0 0 ] {rotation} 1 1"),
        );
        let bench = Bench::new(&before);
        for (verb, last) in [("rotate", "90"), ("mirror", "z")] {
            let sel = "brush[0,0,0..64,64,64]";
            refuses(
                &bench,
                verb,
                &[sel, last],
                &["'brush[0,0,0..64,64,64]:+z': its", says],
            );
        }
    }
}

/// TrenchBroom leaves a face at scale zero as it is, whatever its rotation.
#[test]
fn a_face_at_scale_zero_keeps_its_held_rotation() {
    let before = map(&[worldspawn(&[plain([0.0; 3], [64.0; 3])])]).replace(
        "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
        "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] -1e10 0 1",
    );
    let bench = Bench::new(&before);
    ok(&bench.run("rotate", &["brush[0,0,0..64,64,64]", "90"]));
    let after = bench.text();
    assert!(
        after.contains("[ 1 0 0 0 ] [ 0 -1 0 0 ] -10000000000 0 1"),
        "{after}"
    );
}

#[test]
fn dry_run_reports_and_writes_nothing() {
    let before = map(&[worldspawn(&[textured_box(), ramp()])]);
    for (verb, last) in [("rotate", "90"), ("mirror", "y")] {
        let bench = Bench::new(&before);
        let dry = bench.run(verb, &[RAMP, last, "--dry-run", "--json"]);
        ok(&dry);
        assert_eq!(bench.text(), before);
        let wet = bench.run(verb, &[RAMP, last, "--json"]);
        ok(&wet);
        assert_eq!(json(&dry)["changed"], json(&wet)["changed"]);
        // The other brush keeps its bytes.
        let document = parse(&before);
        let other = document.brush_text(&document.entities[0].brushes[0]);
        assert!(bench.text().contains(&other), "the other brush changed");
    }
}

// Regression: a group's refusal did not say which group.
#[test]
fn a_group_whose_placement_cannot_turn_is_named() {
    let bad = [("_tb_transformation", "1 0 0")];
    let bench = Bench::new(&map(&[
        worldspawn(&[]),
        group(1, "7", &bad, &[plain([0.0; 3], [64.0; 3])]),
    ]));
    let says = ["'group#7': its _tb_transformation is not sixteen"];
    refuses(&bench, "rotate", &["group#7", "90"], &says);
    refuses(&bench, "move", &["group#7", "0,0,8"], &says);
}
