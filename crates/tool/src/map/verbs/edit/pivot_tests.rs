//! The pivot `rotate` and the plane `mirror` take with no `--about`, against
//! where TrenchBroom 2026.2 puts them, and the note that states each.
//!
//! See: context/lib/testing_guide.md

use glam::DVec3;

use super::exact_args::point_text;
use super::grid_test::vertices;
use super::tests::Bench;
use super::turn_tests::{bounds, door, group, light, notes, ok, point, refuses, value};
use crate::map::exact::Solid;
use crate::map::test_maps::{entity, map, parse, plain, worldspawn};

/// The pivot or plane the run's note states, and that the run repeated with
/// it after `--about` writes the same map.
fn default_pivot(text: &str, verb: &str, args: &[&str]) -> String {
    let bench = Bench::new(text);
    let output = bench.run(verb, &[args, &["--json"]].concat());
    ok(&output);
    let (opens, closes) = match verb {
        "rotate" => ("turned about ", " (TrenchBroom's default pivot)"),
        _ => ("mirrored across ", " (TrenchBroom's default plane)"),
    };
    let notes = notes(&output);
    let stated = notes[0]
        .strip_prefix(opens)
        .and_then(|rest| rest.split_once(closes))
        .unwrap_or_else(|| panic!("{notes:?}"))
        .0
        .to_string();
    let about = stated.rsplit(" = ").next().expect("a number");
    let again = Bench::new(text);
    let output = again.run(verb, &[args, &["--about", about, "--json"]].concat());
    ok(&output);
    assert_eq!(
        again.text(),
        bench.text(),
        "{verb} {args:?} --about {about}"
    );
    let said = self::notes(&output);
    assert!(
        !said.iter().any(|note| note.contains("default")),
        "{said:?}"
    );
    stated
}

/// Each pivot as TrenchBroom 2026.2 takes it at grid 1: the bounds centre
/// snapped for `rotate`, halves away from zero, and to half the grid for
/// `mirror`.
#[test]
fn default_pivots_are_trenchbrooms() {
    let one = |min: [f64; 3], max: [f64; 3]| map(&[worldspawn(&[plain(min, max)])]);
    let odd = one([0.0; 3], [3.0, 5.0, 8.0]);
    let sel = ["brush[0,0,0..3,5,8]"];
    assert_eq!(default_pivot(&odd, "rotate", &[sel[0], "90"]), "2,3,4");
    assert_eq!(default_pivot(&odd, "mirror", &[sel[0], "x"]), "x = 1.5");
    assert_eq!(default_pivot(&odd, "mirror", &[sel[0], "y"]), "y = 2.5");
    assert_eq!(default_pivot(&odd, "mirror", &[sel[0], "z"]), "z = 4");
    let bench = Bench::new(&odd);
    ok(&bench.run("rotate", &[sel[0], "90"]));
    // (0,0)..(3,5) about (2,3): (x, y) goes to (5 - y, 1 + x).
    let turned = (DVec3::new(0.0, 1.0, 0.0), DVec3::new(5.0, 4.0, 8.0));
    assert_eq!(bounds(&bench.text()), turned);
    // An odd width flips in place.
    ok(&bench.run("mirror", &["brush[0,1,0..5,4,8]", "x"]));
    assert_eq!(bounds(&bench.text()), turned);

    let below = one([-3.0, -5.0, -8.0], [0.0; 3]);
    let sel = "brush[-3,-5,-8..0,0,0]";
    assert_eq!(default_pivot(&below, "rotate", &[sel, "90"]), "-2,-3,-4");
    assert_eq!(default_pivot(&below, "mirror", &[sel, "x"]), "x = -1.5");
}

/// RG-11 and RG-20: at `--grid 16` the pivots land on the 16 grid and on
/// its half; without a grid `rotate` takes the centre as it is and `mirror`
/// TrenchBroom's smallest grid. A decimal grid keeps its true multiples.
#[test]
fn default_pivots_follow_the_grid() {
    let grouped = map(&[
        worldspawn(&[]),
        group(1, "1", &[], &[plain([0.0; 3], [48.0, 32.0, 16.0])]),
    ]);
    let run = |verb, last, grid| default_pivot(&grouped, verb, &["group#1", last, "--grid", grid]);
    assert_eq!(run("rotate", "90", "16"), "32,16,16");
    assert_eq!(run("rotate", "90", "none"), "24,16,8");
    assert_eq!(run("mirror", "x", "16"), "x = 24");
    assert_eq!(run("mirror", "x", "none"), "x = 24");

    let fine = map(&[worldspawn(&[plain([0.0; 3], [0.3, 0.5, 2.0])])]);
    let sel = "brush[0,0,0..0.3,0.5,2]";
    let run = |verb, last, grid| default_pivot(&fine, verb, &[sel, last, "--grid", grid]);
    assert_eq!(run("rotate", "90", "0.1"), "0.2,0.3,1");
    assert_eq!(run("rotate", "90", "none"), "0.15,0.25,1");
    assert_eq!(run("mirror", "x", "0.1"), "x = 0.2");
    assert_eq!(run("mirror", "x", "0.2"), "x = 0.2");
    assert_eq!(run("mirror", "x", "none"), "x = 0.125");
    assert_eq!(run("mirror", "y", "0.125"), "y = 0.25");
}

/// Why no default pivot refuses for the grid (Verbs 23): boxes on the grid
/// of every parity turn and flip onto it, the row's own `0..8` by `0..3`
/// among them. The grid test runs on each, and would refuse.
#[test]
fn default_pivots_keep_every_on_grid_vertex() {
    for (grid, step) in [
        ("1", 1.0),
        ("16", 16.0),
        ("0.5", 0.5),
        ("0.125", 0.125),
        ("3", 3.0),
    ] {
        for (low, width, depth) in [(0.0, 8.0, 3.0), (-5.0, 3.0, 3.0), (7.0, 2.0, 1.0)] {
            let at = |steps: f64| steps * step;
            let brush = plain([at(low), 0.0, 0.0], [at(low + width), at(depth), at(5.0)]);
            let before = map(&[worldspawn(&[brush])]);
            for (verb, last) in [
                ("rotate", "90"),
                ("rotate", "180"),
                ("mirror", "x"),
                ("mirror", "y"),
                ("mirror", "z"),
            ] {
                let bench = Bench::new(&before);
                ok(&bench.run(verb, &["--all", "kind:brush", last, "--grid", grid]));
                let (low, high) = bounds(&bench.text());
                for value in low.to_array().into_iter().chain(high.to_array()) {
                    let steps = value / step;
                    assert!(
                        (steps - steps.round()).abs() < 1e-9,
                        "{verb} {last}: {value}"
                    );
                }
            }
        }
    }
}

/// What the bounds count: a point entity by its class's box, or 8 each way
/// when the class gives none; a brush entity and a group by their members,
/// at any depth.
#[test]
fn default_pivot_counts_boxes_and_members() {
    // `map_note`'s box is 4 each way, `player_spawn`'s 24 down and 32 up.
    let before = map(&[
        worldspawn(&[]),
        entity(
            1,
            &[("classname", "kinematic_mover"), ("origin", "0 0 0")],
            &[],
        ),
        point(2, "map_note", "100 0 0", &[]),
        point(3, "player_spawn", "300 0 0", &[]),
    ]);
    let run = |bounds: &str, verb: &str, last: &str| {
        default_pivot(&before, verb, &["--all", bounds, last, "--grid", "none"])
    };
    assert_eq!(run("bounds:-1,-1,-1..101,1,1", "rotate", "90"), "48,0,0");
    // -4..316 along x, -24..32 along z.
    assert_eq!(run("bounds:99,-1,-1..301,1,1", "rotate", "90"), "206,0,4");

    let nested = map(&[
        worldspawn(&[]),
        group(1, "1", &[], &[plain([0.0; 3], [16.0; 3])]),
        group(2, "2", &[("_tb_group", "1")], &[]),
        door(
            3,
            &[("_tb_group", "2")],
            &[plain([240.0, 0.0, 0.0], [256.0; 3])],
        ),
        light(4, "0 -120 0", &[("_tb_group", "2")]),
    ]);
    assert_eq!(
        default_pivot(&nested, "rotate", &["group#1", "90"]),
        "124,64,124"
    );
}

/// A point entity alone turns about its own origin, off the grid or not;
/// beside another both turn about the one centre.
#[test]
fn two_lights_turn_about_one_pivot() {
    let before = map(&[
        worldspawn(&[]),
        light(1, "0.3 0.7 24.1", &[("angle", "0")]),
        light(2, "512.3 0.7 24.1", &[]),
    ]);
    let alone = default_pivot(&before, "rotate", &["light@0.3,0.7,24.1", "90"]);
    assert_eq!(alone, "0.3,0.7,24.1");
    let bench = Bench::new(&before);
    ok(&bench.run("rotate", &["light@0.3,0.7,24.1", "90"]));
    let after = bench.text();
    assert_eq!(value(&after, 1, "origin").as_deref(), Some("0.3 0.7 24.1"));
    assert_eq!(value(&after, 1, "angle").as_deref(), Some("90"));

    let before = map(&[
        worldspawn(&[]),
        light(1, "0 0 24", &[]),
        light(2, "512 0 24", &[]),
    ]);
    let args = ["--all", "class:light", "90"];
    assert_eq!(default_pivot(&before, "rotate", &args), "256,0,24");
    let bench = Bench::new(&before);
    ok(&bench.run("rotate", &args));
    let after = bench.text();
    assert_eq!(value(&after, 1, "origin").as_deref(), Some("256 -256 24"));
    assert_eq!(value(&after, 2, "origin").as_deref(), Some("256 256 24"));
}

/// A group with no members has no bounds: it needs `--about`. What no
/// motion carries says so instead.
#[test]
fn a_selection_without_bounds_needs_about() {
    let before = map(&[worldspawn(&[]), group(1, "1", &[], &[])]);
    let bench = Bench::new(&before);
    refuses(&bench, "rotate", &["group#1", "90"], &["pass --about"]);
    let output = bench.run("rotate", &["worldspawn", "90"]);
    assert_eq!(output.code, 1, "{output:?}");
    assert!(
        output.stderr.contains("worldspawn cannot rotate"),
        "{output:?}"
    );
    assert!(!output.stderr.contains("--about"), "{output:?}");
    refuses(&bench, "mirror", &["worldspawn", "x"], &["cannot mirror"]);
    ok(&bench.run("rotate", &["group#1", "90", "--about", "8,0,0"]));
    let placed = value(&bench.text(), 1, "_tb_transformation");
    assert_eq!(placed.as_deref(), Some("0 -1 0 8 1 0 0 -8 0 0 1 0 0 0 0 1"));
}

/// Four slopes written to six decimals meet near one corner, not in it.
/// TrenchBroom corrects the corner to the whole number beside it, and so
/// does the default pivot; the grid test does where it reads the brush in
/// doubles, as one with a plane that bounds nothing.
#[test]
fn a_corner_beside_a_whole_number_counts_as_on_it() {
    let axes = "wall [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1";
    let slopes = [
        format!("( 0 0 0 ) ( 1 0 0 ) ( 0 1 0 ) {axes}\n"),
        format!("( 0 0 0 ) ( 32 32 48 ) ( 64 0 0 ) {axes}\n"),
        format!("( 64 0 0 ) ( 32.000002 31.999999 48.000001 ) ( 64 64 0 ) {axes}\n"),
        format!("( 64 64 0 ) ( 32 32 48 ) ( 0 64 0 ) {axes}\n"),
        format!("( 0 64 0 ) ( 32 32 48.000003 ) ( 0 0 0 ) {axes}\n"),
    ]
    .concat();
    let above = format!("( 0 0 99 ) ( 0 1 99 ) ( 1 0 99 ) {axes}\n");
    for (brush, sound) in [(slopes.clone(), true), (slopes + &above, false)] {
        let before = map(&[worldspawn(&[brush])]);
        let run = |verb, last| {
            let args = ["--all", "kind:brush", last, "--grid", "none"];
            default_pivot(&before, verb, &args)
        };
        assert_eq!(run("rotate", "90"), "32,32,24");
        assert_eq!(run("mirror", "z"), "z = 24");
        let brush = &parse(&before).entities[0].brushes[0];
        assert_eq!(Solid::of_brush(brush).is_ok(), sound);
        if !sound {
            let held: Vec<String> = vertices(brush).iter().map(point_text).collect();
            assert!(held.iter().any(|corner| corner == "32,32,48"), "{held:?}");
        }
    }
}
