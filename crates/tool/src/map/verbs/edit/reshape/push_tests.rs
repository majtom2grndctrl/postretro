//! `push` as a caller sees it: exit status, the brush written, the lines
//! it keeps, and the report.
//!
//! See: context/lib/testing_guide.md

use super::super::exact_args::box_solid;
use super::super::tests::{Bench, json};
use crate::map::document::Document;
use crate::map::edit::translate::face_order;
use crate::map::exact::{Point, Solid};
use crate::map::output::Output;
use crate::map::test_maps::{cuboid, entity, map, parse, plain, worldspawn};

fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

fn refuses(bench: &Bench, args: &[&str], says: &[&str]) {
    let before = bench.text();
    let output = bench.run("push", args);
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

fn at(text: &str) -> Point {
    super::super::exact_args::point("test", text).unwrap_or_else(|_| panic!("`{text}` is a point"))
}

fn boxed(low: &str, high: &str) -> Solid {
    box_solid(&at(low), &at(high)).expect("a box")
}

fn solid(document: &Document, entity: usize, brush: usize) -> Solid {
    Solid::of_brush(&document.entities[entity].brushes[brush]).expect("a closed solid")
}

/// The face lines of brush `brush` of `entity`, as written.
fn lines(text: &str, entity: usize, brush: usize) -> Vec<String> {
    let document = parse(text);
    document.entities[entity].brushes[brush]
        .faces
        .iter()
        .map(|face| crate::map::style::face_line(face, "\n"))
        .collect()
}

/// The face line of `text`'s only brush whose points all lie at `z`.
fn line_at_z(text: &str, z: &str) -> String {
    text.lines()
        .find(|line| {
            let points: Vec<&str> = line
                .split('(')
                .skip(1)
                .take(3)
                .map(|point| point.split(')').next().unwrap_or_default().trim())
                .collect();
            points.len() == 3 && points.iter().all(|point| point.ends_with(&format!(" {z}")))
        })
        .unwrap_or_else(|| panic!("a face at z {z}: {text}"))
        .to_string()
}

/// A Standard face line through three points.
fn standard_line(points: [[i64; 3]; 3], texture: &str) -> String {
    let [a, b, c] = points.map(|[x, y, z]| format!("( {x} {y} {z} )"));
    format!("{a} {b} {c} {texture} 0 0 0 1 1\n")
}

/// A 64-unit cube with its top +x edge chamfered 16 deep: the top and the
/// chamfer carry `cap`, the rest `wall`. Lines: -x, -y, -z, +z, +y, +x,
/// chamfer.
fn chamfered() -> String {
    let faces = [
        ([[0, 0, 0], [0, 1, 0], [0, 0, 1]], "wall"),
        ([[0, 0, 0], [0, 0, 1], [1, 0, 0]], "wall"),
        ([[0, 0, 0], [1, 0, 0], [0, 1, 0]], "wall"),
        ([[64, 64, 64], [64, 65, 64], [65, 64, 64]], "cap"),
        ([[64, 64, 64], [65, 64, 64], [64, 64, 65]], "wall"),
        ([[64, 64, 64], [64, 64, 65], [64, 65, 64]], "wall"),
        ([[48, 0, 64], [48, 64, 64], [64, 0, 48]], "cap"),
    ];
    let brush: String = faces
        .iter()
        .map(|&(points, texture)| standard_line(points, texture))
        .collect();
    map(&[worldspawn(&[brush])])
}

#[test]
fn push_steps_refuses_the_opposite_side_and_oblique_without_by_and_notes_an_erased_face() {
    let before = map(&[worldspawn(&[plain([0.0; 3], [64.0; 3])])]);
    let bench = Bench::new(&before);
    let face = "brush[0,0,0..64,64,64]:+z";
    refuses(&bench, &[face, "-64"], &["opposite side", "remove"]);
    refuses(&bench, &[face, "-80"], &["opposite side"]);
    ok(&bench.run("push", &[face, "1"]));
    let after = bench.text();
    let document = parse(&after);
    assert!(solid(&document, 0, 0).same_as(&boxed("0,0,0", "64,64,65")));
    // Every face but the pushed one keeps its line; the faces stand in
    // TrenchBroom's order.
    let (old, new) = (lines(&before, 0, 0), lines(&after, 0, 0));
    let changed: Vec<usize> = (0..6).filter(|&at| old[at] != new[at]).collect();
    assert_eq!(changed, vec![3], "{after}");
    let faces = &document.entities[0].brushes[0].faces;
    assert!(
        faces
            .windows(2)
            .all(|pair| face_order(&pair[0], &pair[1]).is_le())
    );

    // The chamfer is oblique: a distance refuses.
    let bench = Bench::new(&chamfered());
    let output = bench.run("push", &["brush[0,0,0..64,64,64]:(0.7071,0,0.7071)", "8"]);
    assert_eq!(output.code, 1, "{output:?}");
    assert!(output.stderr.contains("is not axial"), "{}", output.stderr);

    let output = bench.run("push", &["brush[0,0,0..64,64,64]:+z", "-16", "--json"]);
    ok(&output);
    let notes = json(&output)["notes"].to_string();
    assert!(
        notes.contains("erased") && notes.contains("0.7071"),
        "{notes}"
    );
    let document = parse(&bench.text());
    assert!(solid(&document, 0, 0).same_as(&boxed("0,0,0", "64,64,48")));
    assert_eq!(document.entities[0].brushes[0].faces.len(), 6);
}

#[test]
fn two_faces_of_one_brush_push_in_order_and_an_erased_one_refuses() {
    let textures = ["wall", "wall", "wall", "cap", "wall", "cap"];
    let bench = Bench::new(&map(&[worldspawn(&[cuboid(
        [0.0; 3], [64.0; 3], textures,
    )])]));
    let output = bench.run(
        "push",
        &["kind:face", "texture:cap", "16", "--all", "--json"],
    );
    ok(&output);
    let report = json(&output);
    assert_eq!(
        report["changed"].as_array().map(Vec::len),
        Some(1),
        "{report}"
    );
    let document = parse(&bench.text());
    assert!(solid(&document, 0, 0).same_as(&boxed("0,0,0", "80,64,80")));

    // The top's push erases the chamfer, which is pushed next.
    let bench = Bench::new(&chamfered());
    refuses(
        &bench,
        &["kind:face", "texture:cap", "--by", "0,0,-16", "--all"],
        &[
            "brush[0,0,0..64,64,64]:(0.7071,0,0.7071)",
            "an earlier push",
        ],
    );
}

#[test]
fn pushed_texture_fields_match_move_and_by_writes_the_plane_not_the_vector() {
    // A top face whose u axis leans out of its plane: the move along its
    // normal shifts the u offset.
    let leaning = plain([0.0; 3], [64.0; 3]).replace(
        "( 64 64 64 ) ( 64 65 64 ) ( 65 64 64 ) wall [ 1 0 0 0 ]",
        "( 64 64 64 ) ( 64 65 64 ) ( 65 64 64 ) wall [ 0.6 0 0.8 3 ]",
    );
    for brush in [leaning, standard_box()] {
        let before = map(&[worldspawn(&[brush])]);
        let pushed = Bench::new(&before);
        ok(&pushed.run("push", &["brush[0,0,0..64,64,64]:+z", "32"]));
        let moved = Bench::new(&before);
        ok(&moved.run("move", &["brush[0,0,0..64,64,64]", "0,0,32"]));
        let fields = |text: &str| {
            let line = line_at_z(text, "96");
            line.split_once(" wall ").expect("a texture").1.to_string()
        };
        assert_eq!(fields(&pushed.text()), fields(&moved.text()), "{before}");

        let by = Bench::new(&before);
        ok(&by.run("push", &["brush[0,0,0..64,64,64]:+z", "--by", "5,0,32"]));
        assert_eq!(by.text(), pushed.text());
    }

    // Two vectors that leave the slope on one plane write one face.
    let ramp = |by: &str| {
        let bench = Bench::new(&map(&[worldspawn(&[])]));
        ok(&bench.run_brush(
            "ramp",
            &[
                "0,64,16..128,128,64",
                "--rise",
                "+x",
                "--texture",
                "metal/plate",
            ],
        ));
        ok(&bench.run(
            "push",
            &["brush[0,64,16..128,128,64]:(-0.3511,0,0.9363)", "--by", by],
        ));
        bench.text()
    };
    let up = ramp("0,0,6");
    assert_eq!(up, ramp("-16,0,0"));
    assert!(
        solid(&parse(&up), 0, 0).volume
            > boxed("0,64,16", "128,128,64").volume / crate::map::exact::Q::from_integer(2.into())
    );

    // Under --grid none, a pushed point is not snapped.
    let bench = Bench::new(&map(&[worldspawn(&[])]));
    ok(&bench.run_brush(
        "box",
        &[
            "0,0,0..64,64,37.9995",
            "--texture",
            "rock",
            "--grid",
            "none",
        ],
    ));
    ok(&bench.run(
        "push",
        &[
            "brush[0,0,0..64,64,37.9995]:+z",
            "--by",
            "0,0,16",
            "--grid",
            "none",
        ],
    ));
    let text = bench.text();
    assert!(
        text.contains(" 53.9995 )") && !text.contains(" 54 )"),
        "{text}"
    );
}

/// A 64-unit cube in Standard form.
fn standard_box() -> String {
    plain([0.0; 3], [64.0; 3])
        .lines()
        .map(|line| {
            let (points, _) = line.split_once(" wall ").expect("a face line");
            format!("{points} wall 0 0 0 1 1\n")
        })
        .collect()
}

#[test]
fn push_off_grid_vertices_refuse_and_untouched_ones_do_not_block() {
    let bench = Bench::new(&map(&[worldspawn(&[plain([0.0; 3], [64.0, 64.0, 64.25])])]));
    refuses(
        &bench,
        &["brush[0,0,0..64,64,64.25]:-z", "0.5"],
        &["lies off grid 1"],
    );
    ok(&bench.run(
        "push",
        &["brush[0,0,0..64,64,64.25]:-z", "0.5", "--grid", "0.5"],
    ));
    ok(&bench.run("push", &["brush[0,0,-0.5..64,64,64.25]:-z", "15.5"]));
    let document = parse(&bench.text());
    assert!(solid(&document, 0, 0).same_as(&boxed("0,0,-16", "64,64,64.25")));

    // 17 digits pushed by 0.1 need an 18th.
    let bench = Bench::new(&map(&[worldspawn(&[])]));
    ok(&bench.run_brush(
        "box",
        &[
            "0,0,0..64,64,37.343351417195365",
            "--texture",
            "rock",
            "--grid",
            "none",
        ],
    ));
    refuses(
        &bench,
        &[
            "brush[0,0,0..64,64,37.3434]:+z",
            "--by",
            "0,0,0.1",
            "--grid",
            "none",
        ],
        &["more digits than a map number states"],
    );
}

#[test]
fn push_refuses_an_unsound_brush_and_a_locked_region_by_old_or_new_shape() {
    let open = plain([0.0; 3], [64.0; 3]);
    let open: String = open
        .lines()
        .take(5)
        .map(|line| format!("{line}\n"))
        .collect();
    let bench = Bench::new(&map(&[worldspawn(&[open])]));
    let output = bench.run("push", &["kind:face", "texture:wall", "--all", "8"]);
    assert_eq!(output.code, 1, "{output:?}");
    assert!(
        output.stderr.contains("not a closed convex solid"),
        "{}",
        output.stderr
    );

    let vault = map(&[
        worldspawn(&[plain([128.0, 0.0, 0.0], [192.0, 64.0, 64.0])]),
        entity(
            1,
            &[
                ("classname", "map_region"),
                ("name", "vault"),
                ("locked", "1"),
            ],
            &[plain([0.0; 3], [64.0; 3])],
        ),
    ]);
    let bench = Bench::new(&vault);
    let face = "brush[128,0,0..192,64,64]:-x";
    refuses(
        &bench,
        &[face, "96"],
        &["locked region `vault`", "--force-lock"],
    );
    ok(&bench.run("push", &[face, "64"]));
    let output = bench.run(
        "push",
        &["brush[64,0,0..192,64,64]:-x", "8", "--force-lock", "--json"],
    );
    ok(&output);
    assert!(json(&output)["notes"].to_string().contains("--force-lock"));
    // The region's own brush: no flag reaches it.
    let bench = Bench::new(&vault);
    for force in [false, true] {
        let mut args = vec!["brush[0,0,0..64,64,64]:+z", "8"];
        if force {
            args.push("--force-lock");
        }
        refuses(&bench, &args, &["belongs to locked region `vault`"]);
    }
}

/// Link `booth` in two instances 200 apart along x, each a 32-unit cube
/// whose top is `top`, the second's placement `second`, and `extra` after.
fn booths(second: &str, extra: &[String]) -> String {
    booths_at(200.0, second, extra)
}

/// [`booths`] with the second instance `shift` along x.
fn booths_at(shift: f64, second: &str, extra: &[String]) -> String {
    let group = |number: usize, id: &str, at: f64, transform: Option<&str>| {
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
        let textures = ["wall", "wall", "wall", "top", "wall", "wall"];
        entity(
            number,
            &keys,
            &[cuboid([at, 0.0, 0.0], [at + 32.0, 32.0, 32.0], textures)],
        )
    };
    let mut entities = vec![
        worldspawn(&[]),
        group(1, "1", 0.0, None),
        group(2, "2", shift, Some(second)),
    ];
    entities.extend_from_slice(extra);
    map(&entities)
}

const SHIFTED: &str = "1 0 0 200 0 1 0 0 0 0 1 0 0 0 0 1";

#[test]
fn linked_push_lands_once_in_each_instance_and_turned_or_locked_copies_refuse() {
    let before = booths(SHIFTED, &[]);
    let bench = Bench::new(&before);
    ok(&bench.run("push", &["brush[0,0,0..32,32,32]:+z", "16"]));
    let after = bench.text();
    let document = parse(&after);
    assert!(solid(&document, 1, 0).same_as(&boxed("0,0,0", "32,32,48")));
    assert!(solid(&document, 2, 0).same_as(&boxed("200,0,0", "232,32,48")));
    let (old, new) = (lines(&before, 2, 0), lines(&after, 2, 0));
    assert_eq!(
        (0..6).filter(|&at| old[at] != new[at]).count(),
        1,
        "{after}"
    );

    // A face and its copy, selected together: each moves once.
    let bench = Bench::new(&before);
    ok(&bench.run("push", &["kind:face", "texture:top", "16", "--all"]));
    assert_eq!(bench.text(), after);

    // A quarter turn about z: the run refuses and names the link.
    // The cube maps onto itself, so only the placement turns.
    let turned = booths("0 -1 0 232 1 0 0 0 0 0 1 0 0 0 0 1", &[]);
    let bench = Bench::new(&turned);
    refuses(
        &bench,
        &["brush[0,0,0..32,32,32]:+z", "16"],
        &["turned or mirrored", "link:booth"],
    );

    // The copy lies in a locked region.
    let region = entity(
        3,
        &[
            ("classname", "map_region"),
            ("name", "vault"),
            ("locked", "1"),
        ],
        &[plain([192.0, -64.0, -64.0], [320.0, 128.0, 128.0])],
    );
    let bench = Bench::new(&booths(SHIFTED, &[region]));
    refuses(
        &bench,
        &["brush[0,0,0..32,32,32]:+z", "16"],
        &["brush[200,0,0..232,32,32]", "locked region `vault`"],
    );
    let output = bench.run(
        "push",
        &["brush[0,0,0..32,32,32]:+z", "16", "--force-lock", "--json"],
    );
    ok(&output);
    let notes = json(&output)["notes"].to_string();
    assert!(notes.contains("brush[200,0,0..232,32,32]"), "{notes}");
    let document = parse(&bench.text());
    assert!(solid(&document, 2, 0).same_as(&boxed("200,0,0", "232,32,48")));
}

#[test]
fn a_push_in_a_link_a_fraction_apart_lands_in_each_instance() {
    // `x = 0` and its copy `x = 200.5` reduce to normals of different
    // lengths; the translation still solves.
    let shifted = "1 0 0 200.5 0 1 0 0 0 0 1 0 0 0 0 1";
    let bench = Bench::new(&booths_at(200.5, shifted, &[]));
    ok(&bench.run(
        "push",
        &["brush[0,0,0..32,32,32]:+z", "16", "--grid", "0.5"],
    ));
    let document = parse(&bench.text());
    assert!(solid(&document, 1, 0).same_as(&boxed("0,0,0", "32,32,48")));
    assert!(solid(&document, 2, 0).same_as(&boxed("200.5,0,0", "232.5,32,48")));
}

/// Texture lock wraps a pushed face's offsets by its texture's size, by one
/// texel for a texture not found, and the push warns of it, naming the
/// texture, as `move` does; a texture found warns nothing.
#[test]
fn a_push_by_a_texture_not_found_warns() {
    let text = map(&[worldspawn(&[plain([0.0; 3], [64.0; 3])])]);
    let args = ["brush[0,0,0..64,64,64]:+z", "16", "--json"];
    let bench = Bench::new(&text);
    let output = bench.run("push", &args);
    ok(&output);
    assert_eq!(
        json(&output)["warnings"],
        serde_json::json!([
            "texture `wall` is not found under the map's textures folder, so its offsets wrap by 1"
        ])
    );

    let (_root, bench) = super::super::face_carry_tests::in_mod(&text, &["wall"]);
    let output = bench.run("push", &args);
    ok(&output);
    assert_eq!(
        json(&output)["warnings"],
        serde_json::json!([]),
        "{output:?}"
    );
}
