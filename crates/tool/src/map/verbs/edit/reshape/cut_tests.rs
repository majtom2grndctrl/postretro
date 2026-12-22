//! `clip`, `carve` and `intersect` as a caller sees them: exit status, the
//! brushes written, the bytes kept, and the report.
//!
//! See: context/lib/testing_guide.md

use glam::DVec3;
use num_traits::Zero;

use super::super::exact_args::box_solid;
use super::super::tests::{Bench, json};
use crate::map::document::{Brush, Document, Surface};
use crate::map::edit::transform::transform_brush;
use crate::map::exact::{Point, Q, Solid};
use crate::map::merge::linked::Motion;
use crate::map::output::Output;
use crate::map::query::diff::textures::NOT_FOUND;
use crate::map::style::face_line;
use crate::map::test_maps::{cuboid, entity, map, parse, plain, worldspawn};

fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

fn refuses(bench: &Bench, verb: &str, args: &[&str], says: &[&str]) {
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

/// The run changes nothing, exits 0 and notes each of `says`.
fn untouched(bench: &Bench, verb: &str, args: &[&str], says: &[&str]) {
    let before = bench.text();
    let mut all = args.to_vec();
    all.push("--json");
    let output = bench.run(verb, &all);
    ok(&output);
    assert_eq!(bench.text(), before, "{verb} {args:?} wrote");
    let notes = json(&output)["notes"].to_string();
    for text in says {
        assert!(
            notes.contains(text),
            "`{text}` for {verb} {args:?}: {notes}"
        );
    }
}

fn at(text: &str) -> Point {
    super::super::exact_args::point("test", text).unwrap_or_else(|_| panic!("`{text}` is a point"))
}

fn boxed(low: &str, high: &str) -> Solid {
    box_solid(&at(low), &at(high)).expect("a box")
}

fn solids(document: &Document, entity: usize) -> Vec<Solid> {
    document.entities[entity]
        .brushes
        .iter()
        .map(|brush| Solid::of_brush(brush).expect("a closed solid"))
        .collect()
}

fn total(solids: &[Solid]) -> Q {
    solids
        .iter()
        .fold(Q::zero(), |sum, solid| sum + &solid.volume)
}

/// Each of `written` is the same solid as the one at its place in
/// `expected`.
fn assert_same(written: &[Solid], expected: &[Solid]) {
    assert_eq!(written.len(), expected.len(), "{written:?}");
    for (index, (a, b)) in written.iter().zip(expected).enumerate() {
        assert!(a.same_as(b), "brush {index}: {a:?} is not {b:?}");
    }
}

/// A wall 512 long, 16 thick and 176 high, standing on z 16.
fn wall() -> String {
    map(&[worldspawn(&[plain([0.0, 0.0, 16.0], [512.0, 16.0, 192.0])])])
}

const WALL: &str = "brush[0,0,16..512,16,192]";

#[test]
fn clip_misses_and_face_planes_change_nothing_and_both_sides_conserve_volume() {
    let bench = Bench::new(&wall());
    untouched(&bench, "clip", &[WALL, "x=600"], &["does not cross it"]);
    untouched(&bench, "clip", &[WALL, "x=512"], &["does not cross it"]);
    untouched(
        &bench,
        "clip",
        &[WALL, "x=600", "--keep", "back"],
        &["untouched"],
    );
    refuses(
        &bench,
        "clip",
        &[WALL, "x=600", "--keep", "front"],
        &["use remove"],
    );

    let output = bench.run("clip", &[WALL, "x=256", "--json"]);
    ok(&output);
    let report = json(&output);
    assert_eq!(report["removed"][0]["old"], WALL, "{report}");
    let added = report["added"].as_array().expect("added");
    assert_eq!(added.len(), 2, "{report}");
    for piece in added {
        assert_eq!(piece["source"], WALL, "{report}");
    }
    let document = parse(&bench.text());
    let pieces = solids(&document, 0);
    assert_same(
        &pieces,
        &[
            boxed("0,0,16", "256,16,192"),
            boxed("256,0,16", "512,16,192"),
        ],
    );
    assert_eq!(total(&pieces), boxed("0,0,16", "512,16,192").volume);

    // Front is the side the axis grows toward; three points wound clockwise
    // seen from +x name the same plane.
    for (plane, expected) in [
        (vec!["x=256", "--keep", "front"], "256,0,16..512,16,192"),
        (vec!["x=256", "--keep", "back"], "0,0,16..256,16,192"),
        (
            vec!["256,0,0", "256,0,1", "256,1,0", "--keep", "front"],
            "256,0,16..512,16,192",
        ),
    ] {
        let bench = Bench::new(&wall());
        let mut args = vec![WALL];
        args.extend(plane.iter().copied());
        let output = bench.run("clip", &args);
        ok(&output);
        assert!(output.stdout.starts_with("changed:"), "{output:?}");
        let (low, high) = expected.split_once("..").expect("a box");
        assert_same(&solids(&parse(&bench.text()), 0), &[boxed(low, high)]);
    }
}

#[test]
fn clip_both_then_merge_brushes_gives_the_source_back() {
    let before = wall();
    let bench = Bench::new(&before);
    ok(&bench.run("clip", &[WALL, "x=256"]));
    let merged = bench.merge_brushes(&[]);
    assert_eq!(merged.code, 0, "{merged:?}");
    let (old, new) = (parse(&before), parse(&bench.text()));
    assert_same(&solids(&new, 0), &solids(&old, 0));
    let surfaces = |document: &Document| {
        let mut held: Vec<String> = document.entities[0].brushes[0]
            .faces
            .iter()
            .map(|face| format!("{:?}", face.surface))
            .collect();
        held.sort();
        held
    };
    assert_eq!(surfaces(&new), surfaces(&old));
}

#[test]
fn carve_cuts_a_doorway_into_jambs_and_a_lintel_and_tiles_the_source() {
    let bench = Bench::new(&wall());
    // Touching at a face, missing: unchanged.
    untouched(
        &bench,
        "carve",
        &[WALL, "0,16,16..64,32,64"],
        &["does not overlap"],
    );
    untouched(
        &bench,
        "carve",
        &[WALL, "0,64,16..64,80,64"],
        &["does not overlap"],
    );
    refuses(
        &bench,
        "carve",
        &[WALL, "-8,-8,0..520,24,200"],
        &["wholly inside", "use remove"],
    );

    let output = bench.run("carve", &[WALL, "224,0,16..288,16,112", "--json"]);
    ok(&output);
    let report = json(&output);
    assert_eq!(
        report["added"].as_array().map(Vec::len),
        Some(3),
        "{report}"
    );
    let pieces = solids(&parse(&bench.text()), 0);
    assert_same(
        &pieces,
        &[
            boxed("0,0,16", "224,16,192"),
            boxed("288,0,16", "512,16,192"),
            boxed("224,0,112", "288,16,192"),
        ],
    );

    // A cutter through one corner: the pieces with the overlap tile the
    // source exactly.
    let bench = Bench::new(&wall());
    ok(&bench.run("carve", &[WALL, "480,-8,160..560,8,240"]));
    let pieces = solids(&parse(&bench.text()), 0);
    let source = boxed("0,0,16", "512,16,192");
    let overlap = source
        .intersection(&boxed("480,-8,160", "560,8,240"))
        .expect("an overlap");
    assert_eq!(total(&pieces), &source.volume - &overlap.volume);
    for (index, piece) in pieces.iter().enumerate() {
        assert!(piece.within(&source));
        assert!(piece.intersection(&overlap).is_none());
        for other in &pieces[index + 1..] {
            assert!(piece.intersection(other).is_none());
        }
    }

    // A carve that leaves one piece reports the brush changed.
    let bench = Bench::new(&wall());
    let output = bench.run("carve", &[WALL, "-8,-8,128..520,24,200"]);
    ok(&output);
    assert!(output.stdout.starts_with("changed:"), "{output:?}");
    assert_same(
        &solids(&parse(&bench.text()), 0),
        &[boxed("0,0,16", "512,16,128")],
    );
}

#[test]
fn carve_with_a_wedge_cutter_leaves_a_sloped_side_and_removes_the_cutter() {
    let bench = Bench::new(&wall());
    // A wedge across the wall, its slope rising toward +x.
    ok(&bench.run_brush(
        "convex",
        &[
            "192,-16,16",
            "320,-16,16",
            "320,-16,144",
            "192,32,16",
            "320,32,16",
            "320,32,144",
            "--texture",
            "trim",
        ],
    ));
    let output = bench.run(
        "carve",
        &[WALL, "--cutter", "brush[192,-16,16..320,32,144]", "--json"],
    );
    ok(&output);
    let report = json(&output);
    assert_eq!(
        report["removed"].as_array().map(Vec::len),
        Some(2),
        "{report}"
    );
    let document = parse(&bench.text());
    // The +x plane peels x 320..512; the slope takes the rest above it.
    assert_eq!(document.entities[0].brushes.len(), 2, "the cutter is gone");
    let pieces = solids(&document, 0);
    let wedge = crate::map::exact::hull(
        &[
            "192,-16,16",
            "320,-16,16",
            "320,-16,144",
            "192,32,16",
            "320,32,16",
            "320,32,144",
        ]
        .map(at),
    )
    .expect("a wedge")
    .0;
    let slope = wedge
        .planes
        .iter()
        .find(|plane| plane.axis().is_none())
        .expect("a slope")
        .flipped();
    assert!(
        pieces.iter().any(|piece| piece.planes.contains(&slope)),
        "{pieces:?}"
    );
    let source = boxed("0,0,16", "512,16,192");
    let overlap = source.intersection(&wedge).expect("an overlap");
    assert_eq!(total(&pieces), &source.volume - &overlap.volume);
    // The sloped face takes the cutter's texture.
    assert!(bench.text().contains(" trim "), "{}", bench.text());
}

#[test]
fn intersect_keeps_the_overlap_and_refuses_a_miss() {
    let bench = Bench::new(&map(&[worldspawn(&[
        plain([0.0; 3], [64.0; 3]),
        plain([48.0, -8.0, -8.0], [112.0, 72.0, 72.0]),
    ])]));
    untouched(
        &bench,
        "intersect",
        &["brush[0,0,0..64,64,64]", "-8,-8,-8..72,72,72"],
        &["inside the cutter"],
    );
    for cutter in ["128,0,0..192,64,64", "64,0,0..128,64,64"] {
        refuses(
            &bench,
            "intersect",
            &["brush[0,0,0..64,64,64]", cutter],
            &["use remove"],
        );
    }
    ok(&bench.run(
        "intersect",
        &["brush[0,0,0..64,64,64]", "32,-8,-8..96,72,40"],
    ));
    let document = parse(&bench.text());
    assert_same(&solids(&document, 0)[..1], &[boxed("32,0,0", "64,64,40")]);

    // A brush cutter goes with the run.
    ok(&bench.run(
        "intersect",
        &[
            "brush[32,0,0..64,64,40]",
            "--cutter",
            "brush[48,-8,-8..112,72,72]",
        ],
    ));
    let document = parse(&bench.text());
    assert_same(&solids(&document, 0), &[boxed("48,0,0", "64,64,40")]);
}

#[test]
fn cutter_refusals_and_exposed_face_textures() {
    let textures = ["trim", "trim", "trim", "trim", "trim", "trim"];
    let before = map(&[
        worldspawn(&[
            plain([0.0, 0.0, 16.0], [512.0, 16.0, 192.0]),
            cuboid([224.0, -8.0, 16.0], [288.0, 24.0, 112.0], textures),
        ]),
        entity(1, &[("classname", "light"), ("origin", "0 0 256")], &[]),
    ]);
    let cutter = "brush[224,-8,16..288,24,112]";
    let bench = Bench::new(&before);
    refuses(
        &bench,
        "carve",
        &["kind:brush", "--all", "--cutter", cutter],
        &["also selected"],
    );
    // The selected cutter is not cut with itself, so no second refusal.
    let output = bench.run("carve", &["kind:brush", "--all", "--cutter", cutter]);
    assert!(
        !output.stderr.contains("wholly inside"),
        "{}",
        output.stderr
    );
    refuses(
        &bench,
        "carve",
        &[WALL, "--cutter", "light@0,0,256"],
        &["not one brush"],
    );
    refuses(
        &bench,
        "carve",
        &[WALL, "--cutter", "brush[9,9,9..10,10,10]"],
        &["--cutter"],
    );
    let output = bench.run("carve", &[WALL, "0,0,0..8,8,8", "--cutter", cutter]);
    assert_eq!(output.code, 2, "{output:?}");

    // The jambs' exposed faces take the cutter's face texture, or --texture.
    ok(&bench.run("carve", &[WALL, "--cutter", cutter]));
    let after = bench.text();
    assert_eq!(after.matches(" trim ").count(), 5, "{after}");
    let bench = Bench::new(&before);
    ok(&bench.run("carve", &[WALL, "--cutter", cutter, "--texture", "reveal"]));
    let after = bench.text();
    assert_eq!(after.matches(" reveal ").count(), 5, "{after}");
    assert!(!after.contains(" trim "));

    // An open cutter refuses.
    let open: String = plain([0.0; 3], [8.0; 3])
        .lines()
        .take(5)
        .map(|line| format!("{line}\n"))
        .collect();
    let bench = Bench::new(&map(&[worldspawn(&[
        plain([0.0, 0.0, 16.0], [512.0, 16.0, 192.0]),
        open,
    ])]));
    refuses(
        &bench,
        "carve",
        &[WALL, "--cutter", "brush[0,0,0..9,9,9]"],
        &["not a closed convex solid"],
    );
}

#[test]
fn a_cutter_the_grammar_cannot_read_exits_2_and_writes_nothing() {
    let bench = Bench::new(&map(&[worldspawn(&[
        plain([0.0, 0.0, 16.0], [512.0, 16.0, 192.0]),
        plain([224.0, -8.0, 16.0], [288.0, 24.0, 112.0]),
    ])]));
    let before = bench.text();
    for cutter in ["brush[1,2", "kind:nonsense"] {
        let output = bench.run("carve", &[WALL, "--cutter", cutter]);
        assert_eq!(output.code, 2, "{cutter}: {output:?}");
        assert_eq!(bench.text(), before, "{cutter} wrote");
    }
}

#[test]
fn a_malformed_box_or_point_names_the_word_and_exits_2() {
    let bench = Bench::new(&wall());
    let before = bench.text();
    for (verb, args, says) in [
        ("carve", vec![WALL, "0,0,0..1e2,8,8"], "exponent"),
        (
            "intersect",
            vec![WALL, "0,0,0..8,8"],
            "`8,8` is not a point",
        ),
        (
            "clip",
            vec![WALL, "256,0,0", "256,0,1e0", "256,1,0"],
            "exponent",
        ),
        (
            "clip",
            vec![WALL, "256,0,0", "256,0", "256,1,0"],
            "`256,0` is not a point",
        ),
    ] {
        let output = bench.run(verb, &args);
        assert_eq!(output.code, 2, "{verb} {args:?}: {output:?}");
        assert!(
            output.stderr.contains(says),
            "{verb} {args:?}: {}",
            output.stderr
        );
        assert_eq!(bench.text(), before, "{verb} {args:?} wrote");
    }
}

#[test]
fn a_brush_cutter_that_cuts_nothing_is_still_removed_and_noted() {
    // Touching the wall at its +y face: no overlap with volume. The wall
    // stays as it was; the cutter goes, as every brush cutter does.
    let cutter = "brush[224,16,16..288,32,112]";
    let bench = Bench::new(&map(&[worldspawn(&[
        plain([0.0, 0.0, 16.0], [512.0, 16.0, 192.0]),
        plain([224.0, 16.0, 16.0], [288.0, 32.0, 112.0]),
    ])]));
    let output = bench.run("carve", &[WALL, "--cutter", cutter, "--json"]);
    ok(&output);
    let notes = json(&output)["notes"].to_string();
    for phrase in ["does not overlap", "the cutter cut nothing; removed"] {
        assert!(notes.contains(phrase), "{phrase}: {notes}");
    }
    let after = bench.text();
    assert!(!after.contains("( 224 32 "), "the cutter is gone: {after}");
    assert_eq!(
        after.matches('{').count(),
        2,
        "worldspawn and the wall: {after}"
    );
}

#[test]
fn box_carve_exposes_the_texture_covering_most_area_as_spelled() {
    // The long faces carry Concrete/Wall_02; the ends and top trim.
    let textures = [
        "trim",
        "Concrete/Wall_02",
        "trim",
        "trim",
        "Concrete/Wall_02",
        "trim",
    ];
    let bench = Bench::new(&map(&[worldspawn(&[cuboid(
        [0.0, 0.0, 16.0],
        [512.0, 16.0, 192.0],
        textures,
    )])]));
    ok(&bench.run("carve", &[WALL, "224,0,16..288,16,112"]));
    let after = bench.text();
    // Two kept long faces per piece, then each jamb's inner face and the
    // lintel's underside and two ends.
    assert_eq!(
        after.matches(" Concrete/Wall_02 ").count(),
        2 * 3 + 5,
        "{after}"
    );

    // Equal areas: the first name in byte order.
    let textures = ["b", "a", "b", "a", "b", "a"];
    let bench = Bench::new(&map(&[worldspawn(&[cuboid(
        [0.0; 3], [64.0; 3], textures,
    )])]));
    ok(&bench.run(
        "clip",
        &["brush[0,0,0..64,64,64]", "x=32", "--keep", "back"],
    ));
    let document = parse(&bench.text());
    let exposed = document.entities[0].brushes[0]
        .faces
        .iter()
        .find(|face| face.points.iter().all(|point| point.x == 32.0))
        .expect("the clip face");
    assert_eq!(exposed.surface.texture, "a");
}

#[test]
fn carve_on_a_group_or_brush_entity_cuts_each_brush_it_crosses_and_notes_the_rest() {
    let group = entity(
        1,
        &[
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_name", "walls"),
            ("_tb_id", "1"),
        ],
        &[
            plain([0.0, 0.0, 0.0], [128.0, 16.0, 128.0]),
            plain([256.0, 0.0, 0.0], [384.0, 16.0, 128.0]),
            plain([512.0, 0.0, 0.0], [640.0, 16.0, 128.0]),
        ],
    );
    let door = entity(
        2,
        &[("classname", "func_wall"), ("label", "screen")],
        &[
            plain([0.0, 64.0, 0.0], [128.0, 80.0, 128.0]),
            plain([512.0, 64.0, 0.0], [640.0, 80.0, 128.0]),
        ],
    );
    let before = map(&[worldspawn(&[]), group, door]);
    for selection in ["group#1", "label:screen"] {
        let bench = Bench::new(&before);
        let output = bench.run("carve", &[selection, "96,-8,32..160,88,96", "--json"]);
        ok(&output);
        let report = json(&output);
        let notes = report["notes"].to_string();
        assert!(notes.contains("does not overlap"), "{selection}: {notes}");
        let document = parse(&bench.text());
        let entity = if selection == "group#1" { 1 } else { 2 };
        let count = document.entities[entity].brushes.len();
        // The crossed brush leaves three pieces; the others stay.
        let expected = if selection == "group#1" { 3 + 2 } else { 3 + 1 };
        assert_eq!(count, expected, "{selection}: {}", bench.text());
    }
}

#[test]
fn every_cut_refuses_an_unsound_brush_and_spares_what_it_was_not_given() {
    let open: String = plain([0.0; 3], [64.0; 3])
        .lines()
        .take(5)
        .map(|line| format!("{line}\n"))
        .collect();
    let bench = Bench::new(&map(&[worldspawn(&[open])]));
    for (verb, tool) in [
        ("clip", "x=32"),
        ("carve", "16,16,16..48,48,48"),
        ("intersect", "16,16,16..48,48,48"),
    ] {
        refuses(
            &bench,
            verb,
            &["kind:brush", tool],
            &["not a closed convex solid"],
        );
    }

    // The plane and the cutter cross the second brush too; it keeps its
    // bytes.
    let before = map(&[worldspawn(&[
        plain([0.0; 3], [64.0; 3]),
        plain([0.0, 128.0, 0.0], [64.0, 192.0, 64.0]),
    ])]);
    let spared = plain([0.0, 128.0, 0.0], [64.0, 192.0, 64.0]);
    for (verb, tool) in [
        ("clip", "x=32"),
        ("carve", "16,-8,16..48,200,48"),
        ("intersect", "16,-8,16..48,200,48"),
    ] {
        let bench = Bench::new(&before);
        ok(&bench.run(verb, &["brush[0,0,0..64,64,64]", tool]));
        assert!(bench.text().contains(&spared), "{verb}: {}", bench.text());
    }
}

#[test]
fn a_brush_entitys_last_brush_cannot_be_the_cutter() {
    let bench = Bench::new(&map(&[
        worldspawn(&[plain([0.0, 0.0, 16.0], [512.0, 16.0, 192.0])]),
        entity(
            1,
            &[("classname", "func_wall"), ("label", "plug")],
            &[plain([224.0, -8.0, 16.0], [288.0, 24.0, 112.0])],
        ),
    ]));
    refuses(
        &bench,
        "carve",
        &[WALL, "--cutter", "brush[224,-8,16..288,24,112]"],
        &["leaves", "with no brush", "remove the entity"],
    );
}

/// Link `booth` in two instances, each a 32-unit cube and `extra` brushes;
/// the second 200 along x, or placed by `second`.
fn booths(second: &str, extra: &[[f64; 6]], after: &[String]) -> String {
    let group = |number: usize, id: &str, shift: f64, transform: Option<&str>| {
        let mut keys = vec![
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_name", "booth"),
            ("_tb_id", id),
            ("_tb_linked_group_id", "booth"),
        ];
        if let Some(transform) = transform {
            keys.push(("_tb_transformation", transform));
        }
        let mut brushes = vec![plain([shift, 0.0, 0.0], [shift + 32.0, 32.0, 32.0])];
        for [x0, y0, z0, x1, y1, z1] in extra {
            brushes.push(plain([x0 + shift, *y0, *z0], [x1 + shift, *y1, *z1]));
        }
        entity(number, &keys, &brushes)
    };
    let mut entities = vec![
        worldspawn(&[plain([0.0, 64.0, 0.0], [512.0, 80.0, 64.0])]),
        group(1, "1", 0.0, None),
        group(2, "2", 200.0, Some(second)),
    ];
    entities.extend_from_slice(after);
    map(&entities)
}

const SHIFTED: &str = "1 0 0 200 0 1 0 0 0 0 1 0 0 0 0 1";

#[test]
fn linked_cuts_land_in_every_instance_and_refuse_what_cannot() {
    // `clip x=8` in the first instance lands at x=208 in the second.
    let before = booths(SHIFTED, &[], &[]);
    let bench = Bench::new(&before);
    ok(&bench.run(
        "clip",
        &["brush[0,0,0..32,32,32]", "x=8", "--keep", "front"],
    ));
    let document = parse(&bench.text());
    assert_same(&solids(&document, 1), &[boxed("8,0,0", "32,32,32")]);
    assert_same(&solids(&document, 2), &[boxed("208,0,0", "232,32,32")]);
    for verb in ["carve", "intersect"] {
        let bench = Bench::new(&before);
        ok(&bench.run(verb, &["brush[0,0,0..32,32,32]", "16,-8,-8..40,40,40"]));
        let document = parse(&bench.text());
        let (first, second) = (solids(&document, 1), solids(&document, 2));
        assert_eq!(first.len(), second.len(), "{verb}");
        for (a, b) in first.iter().zip(&second) {
            assert!(a.translated(&at("200,0,0")).same_as(b), "{verb}");
        }
    }

    // A brush and its copy, selected together.
    let bench = Bench::new(&before);
    refuses(
        &bench,
        "carve",
        &[
            "kind:brush",
            "bounds:-8,-8,-8..240,40,40",
            "--all",
            "16,-8,-8..40,40,40",
        ],
        &["its copy", "link:booth"],
    );

    // A quarter-turned instance refuses; so does a copy 0.00005 off.
    let turned = booths("0 -1 0 232 1 0 0 0 0 0 1 0 0 0 0 1", &[], &[]);
    let bench = Bench::new(&turned);
    refuses(
        &bench,
        "clip",
        &["brush[0,0,0..32,32,32]", "x=8"],
        &["turned or mirrored", "link:booth"],
    );
    let off = before.replace("( 232 32 32 )", "( 232.00005 32 32 )");
    assert_ne!(off, before);
    let bench = Bench::new(&off);
    refuses(
        &bench,
        "clip",
        &["brush[0,0,0..32,32,32]", "x=8", "--grid", "none"],
        &["link:booth"],
    );
}

#[test]
fn a_linked_copys_exposed_face_carries_the_selected_one_with_texture_lock() {
    let bench = Bench::new(&booths(SHIFTED, &[], &[]));
    ok(&bench.run(
        "carve",
        &[
            "brush[0,0,0..32,32,32]",
            "16,-8,-8..40,40,40",
            "--texture",
            "cut",
        ],
    ));
    let document = parse(&bench.text());
    let (selected, copy) = (
        &document.entities[1].brushes[0],
        &document.entities[2].brushes[0],
    );
    let exposed = |brush: &Brush| -> Vec<(String, Surface)> {
        brush
            .faces
            .iter()
            .filter(|face| face.surface.texture == "cut")
            .map(|face| (face_line(face, "\n"), face.surface.clone()))
            .collect()
    };
    // The copy's exposed face is the selected one as `move` carries it:
    // the Valve rotation turns as the lock turns it, where a fresh face
    // would read 0.
    let mut twin = selected.clone();
    transform_brush(
        &mut twin,
        &Motion::shift(DVec3::new(200.0, 0.0, 0.0)),
        |_| NOT_FOUND,
    );
    let (copy, twin, selected) = (exposed(copy), exposed(&twin), exposed(selected));
    assert_eq!(copy.len(), 1, "{copy:?}");
    assert_eq!(copy, twin);
    assert_ne!(copy[0].1, selected[0].1);
}

#[test]
fn linked_cutters_go_from_every_instance_and_a_copy_cannot_be_the_cutter() {
    // A cutter inside the first instance, cutting the world wall outside.
    let before = booths(SHIFTED, &[[0.0, 56.0, 0.0, 32.0, 88.0, 32.0]], &[]);
    let bench = Bench::new(&before);
    let output = bench.run(
        "carve",
        &[
            "brush[0,64,0..512,80,64]",
            "--cutter",
            "brush[0,56,0..32,88,32]",
            "--json",
        ],
    );
    ok(&output);
    let report = json(&output);
    let removed = report["removed"].to_string();
    assert!(
        removed.contains("brush[0,56,0..32,88,32]")
            && removed.contains("brush[200,56,0..232,88,32]"),
        "{report}"
    );
    let document = parse(&bench.text());
    assert_eq!(document.entities[1].brushes.len(), 1);
    assert_eq!(document.entities[2].brushes.len(), 1);
    assert_same(&solids(&document, 0)[..1], &[boxed("32,64,0", "512,80,64")]);

    // The cutter is the selected brush's copy.
    let bench = Bench::new(&booths(SHIFTED, &[], &[]));
    refuses(
        &bench,
        "carve",
        &[
            "brush[0,0,0..32,32,32]",
            "--cutter",
            "brush[200,0,0..232,32,32]",
        ],
        &["also selected", "link:booth"],
    );

    // The copy lies in a locked region: refused, and forced, flagged.
    let region = entity(
        3,
        &[
            ("classname", "map_region"),
            ("name", "vault"),
            ("locked", "1"),
        ],
        &[plain([192.0, -64.0, -64.0], [320.0, 40.0, 128.0])],
    );
    let bench = Bench::new(&booths(SHIFTED, &[], &[region]));
    let args = ["brush[0,0,0..32,32,32]", "16,-8,-8..40,40,40"];
    refuses(
        &bench,
        "carve",
        &args,
        &["brush[200,0,0..232,32,32]", "locked region `vault`"],
    );
    let mut forced = args.to_vec();
    forced.extend(["--force-lock", "--json"]);
    let output = bench.run("carve", &forced);
    ok(&output);
    assert!(
        json(&output)["notes"]
            .to_string()
            .contains("brush[200,0,0..232,32,32]")
    );
    let document = parse(&bench.text());
    assert_same(&solids(&document, 2), &[boxed("200,0,0", "216,32,32")]);
}

#[test]
fn split_pieces_stand_where_their_sources_stood_and_comments_renumber() {
    let a = plain([0.0, 0.0, 0.0], [128.0, 16.0, 128.0]);
    let cutter = cuboid([32.0, -8.0, 0.0], [96.0, 120.0, 64.0], ["cut"; 6]);
    let b = plain([0.0, 96.0, 0.0], [128.0, 112.0, 128.0]);
    let before = map(&[worldspawn(&[a, cutter, b])]);
    let bench = Bench::new(&before);
    let output = bench.run(
        "carve",
        &[
            "kind:brush",
            "texture:wall",
            "--all",
            "--cutter",
            "brush[32,-8,0..96,120,64]",
            "--json",
        ],
    );
    ok(&output);
    let after = bench.text();
    let labels: Vec<&str> = after
        .lines()
        .filter(|line| line.starts_with("// brush"))
        .collect();
    let expected: Vec<String> = (0..6).map(|n| format!("// brush {n}")).collect();
    assert_eq!(labels, expected, "{after}");
    let pieces = solids(&parse(&after), 0);
    // A's three pieces, then B's.
    assert!(
        pieces[..3]
            .iter()
            .all(|piece| piece.within(&boxed("0,0,0", "128,16,128")))
    );
    assert!(
        pieces[3..]
            .iter()
            .all(|piece| piece.within(&boxed("0,96,0", "128,112,128")))
    );

    // A map numbered otherwise keeps its comments as written.
    let odd = before.replace("// brush 1", "// brush 7");
    let bench = Bench::new(&odd);
    ok(&bench.run(
        "carve",
        &[
            "kind:brush",
            "texture:wall",
            "--all",
            "--cutter",
            "brush[32,-8,0..96,120,64]",
        ],
    ));
    let after = bench.text();
    assert_eq!(after.matches("// brush").count(), 2, "{after}");
    assert!(
        after.contains("// brush 0\n") && after.contains("// brush 2\n"),
        "{after}"
    );
    assert!(
        !after.contains("// brush 7"),
        "the cutter and its comment are gone: {after}"
    );
}

#[test]
fn one_refusing_brush_writes_nothing_and_a_missed_one_is_noted() {
    let bench = Bench::new(&map(&[worldspawn(&[
        plain([0.0; 3], [128.0; 3]),
        plain([32.0; 3], [64.0; 3]),
        plain([512.0; 3], [576.0; 3]),
    ])]));
    let output = bench.run(
        "carve",
        &["kind:brush", "--all", "16,16,16..80,80,80", "--json"],
    );
    assert_eq!(output.code, 1, "{output:?}");
    assert!(
        output.stderr.contains("brush[32,32,32..64,64,64]"),
        "{}",
        output.stderr
    );
    assert!(output.stderr.contains("use remove"), "{}", output.stderr);
    assert!(
        !output.stderr.contains("brush[512,512,512"),
        "{}",
        output.stderr
    );

    let output = bench.run("carve", &["kind:brush", "16,16,16..80,80,80"]);
    assert_eq!(output.code, 1, "{output:?}");
    assert!(
        output.stderr.contains("brush[0,0,0..128,128,128]"),
        "{}",
        output.stderr
    );
}

#[test]
fn a_restored_carve_warns_of_a_lost_write() {
    let before = map(&[worldspawn(&[
        plain([0.0, 0.0, 16.0], [512.0, 16.0, 192.0]),
        plain([224.0, -8.0, 16.0], [288.0, 24.0, 112.0]),
    ])]);
    let bench = Bench::new(&before);
    ok(&bench.run("carve", &[WALL, "--cutter", "brush[224,-8,16..288,24,112]"]));
    bench.replace(&before);
    let dry = bench.run("clip", &[WALL, "x=8", "--dry-run"]);
    ok(&dry);
    assert!(dry.stderr.contains("missing or reverted"), "{}", dry.stderr);
    // The dry run leaves the record; the next run still warns.
    let again = bench.run("clip", &[WALL, "x=8", "--json"]);
    ok(&again);
    let warnings = json(&again)["warnings"].to_string();
    assert!(warnings.contains("missing or reverted"), "{warnings}");
    assert!(
        warnings.contains(WALL) && warnings.contains("brush[224,-8,16..288,24,112]"),
        "{warnings}"
    );
}

#[test]
fn a_grid_none_clip_through_a_ramp_writes_both_pieces() {
    let bench = Bench::new(&map(&[worldspawn(&[])]));
    ok(&bench.run_brush(
        "ramp",
        &[
            "0,0,0..192,64,64",
            "--rise",
            "+x",
            "--texture",
            "metal/plate",
        ],
    ));
    refuses(&bench, "clip", &["kind:brush", "x=100"], &["off grid 1"]);
    let output = bench.run("clip", &["kind:brush", "x=100", "--grid", "none"]);
    ok(&output);
    let pieces = solids(&parse(&bench.text()), 0);
    assert_eq!(pieces.len(), 2);
    let ramp = crate::map::exact::hull(
        &[
            "0,0,0",
            "192,0,0",
            "0,64,0",
            "192,64,0",
            "192,0,64",
            "192,64,64",
        ]
        .map(at),
    )
    .expect("a ramp")
    .0;
    assert_eq!(total(&pieces), ramp.volume);
}

/// A cut's carry into a linked copy wraps the copy's offsets by its
/// texture's size, by one texel for a texture not found, and warns of it,
/// naming the texture, as `move` does; a texture found warns nothing.
#[test]
fn a_linked_cuts_carry_by_a_texture_not_found_warns() {
    let warning =
        "texture `wall` is not found under the map's textures folder, so its offsets wrap by 1";
    let args = ["brush[0,0,0..32,32,32]", "x=8", "--keep", "front", "--json"];
    let bench = Bench::new(&booths(SHIFTED, &[], &[]));
    let output = bench.run("clip", &args);
    ok(&output);
    let warnings = json(&output)["warnings"].to_string();
    assert!(warnings.contains(warning), "{warnings}");
    assert_eq!(
        output.stderr.matches(warning).count(),
        1,
        "{}",
        output.stderr
    );

    let (_root, bench) =
        super::super::face_carry_tests::in_mod(&booths(SHIFTED, &[], &[]), &["wall"]);
    let output = bench.run("clip", &args);
    ok(&output);
    assert_eq!(
        json(&output)["warnings"],
        serde_json::json!([]),
        "{output:?}"
    );
}

// Regression: an unwritable face was found as read by its normal alone,
// so a cut face parallel to the face it replaced was named as that face.
/// A clip keeping the wall's low side replaces its +x face with one at
/// x 256. That new face takes the map's scale for `wall`, past the largest
/// `f32`, so the run refuses it: named as a face of the wall, not as the
/// +x face the cut removed.
#[test]
fn clip_names_an_unwritable_cut_face_by_its_brush() {
    let before = wall().replace("] 0 1 1", "] 0 1e39 1e39");
    let bench = Bench::new(&before);
    refuses(
        &bench,
        "clip",
        &[WALL, "x=256", "--keep", "back"],
        &[&format!("a face of '{WALL}': the edit would write")],
    );
    let output = bench.run("clip", &[WALL, "x=256", "--keep", "back"]);
    assert!(!output.stderr.contains(":+x'"), "{}", output.stderr);
}
