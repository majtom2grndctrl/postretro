//! The create verbs as a caller sees them: exit status, the brushes written,
//! and every other byte of the map.
//!
//! See: context/lib/testing_guide.md

use glam::DVec3;
use num_traits::Zero;

use super::super::exact_args::{box_solid, plane_direction};
use super::super::face_carry_tests::in_mod;
use super::super::link_fixture::{
    TEXTURES, assert_exact_instances, block, mirror, quarter, rooms, wedge,
};
use super::super::tests::{Bench, json};
use crate::map::document::{Brush, Document, Entity, SurfaceField};
use crate::map::edit::transform::transform_brush;
use crate::map::exact::{Plane, Point, Q, Solid, face_points, hull};
use crate::map::merge::linked::Motion;
use crate::map::output::Output;
use crate::map::query::diff::textures::NOT_FOUND;
use crate::map::style::face_line;
use crate::map::test_maps::{entity, map, parse, plain, worldspawn};

/// Run `postretro map brush <shape> <map> <rest>…`.
fn brush(bench: &Bench, shape: &str, rest: &[&str]) -> Output {
    bench.run_brush(shape, rest)
}

fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

/// The run refuses with `code`, writes nothing, and says each of `says`.
fn refuses(bench: &Bench, shape: &str, args: &[&str], code: i32, says: &[&str]) {
    let before = bench.text();
    let output = brush(bench, shape, args);
    assert_eq!(output.code, code, "{args:?}: {output:?}");
    assert_eq!(bench.text(), before, "{args:?} wrote");
    for text in says {
        assert!(
            output.stderr.contains(text),
            "`{text}` for {args:?}: {}",
            output.stderr
        );
    }
}

/// `x,y,z` as an exact point.
fn at(text: &str) -> Point {
    super::super::exact_args::point("test", text).unwrap_or_else(|_| panic!("`{text}` is a point"))
}

fn q(value: i64) -> Q {
    Q::from_integer(value.into())
}

fn cuboid(low: &str, high: &str) -> Solid {
    box_solid(&at(low), &at(high)).expect("a box")
}

/// Each brush of `entity` as an exact solid.
fn solids(entity: &Entity) -> Vec<Solid> {
    entity
        .brushes
        .iter()
        .map(|brush| Solid::of_brush(brush).expect("a written brush is a closed solid"))
        .collect()
}

/// The lines `after` holds that `before` does not, which must be one run
/// of lines: `before` is `after` without them.
fn inserted(before: &str, after: &str) -> Vec<String> {
    let (old, new): (Vec<_>, Vec<_>) = (before.lines().collect(), after.lines().collect());
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    assert_eq!(
        head + tail,
        old.len(),
        "only inserted lines differ:\n{after}"
    );
    new[head..new.len() - tail]
        .iter()
        .map(|line| line.to_string())
        .collect()
}

/// Each written solid is the expected one, in order.
fn assert_same(written: &[Solid], expected: &[Solid]) {
    assert_eq!(written.len(), expected.len(), "{written:?}");
    for (index, (a, b)) in written.iter().zip(expected).enumerate() {
        assert!(a.same_as(b), "brush {index}: {a:?} is not {b:?}");
    }
}

/// A box in Standard form: no texture axes on its lines.
fn standard(min: [f64; 3], max: [f64; 3]) -> String {
    plain(min, max)
        .lines()
        .map(|line| {
            let (points, _) = line.split_once(" wall ").expect("a face line");
            format!("{points} wall 0 0 0 1 1\n")
        })
        .collect()
}

/// The texture of `brush`'s face on each axis direction.
fn face_textures(document: &Document, entity: usize, brush: usize) -> Vec<((usize, bool), String)> {
    document.entities[entity].brushes[brush]
        .faces
        .iter()
        .map(|face| {
            let plane =
                Plane::from_points(&face_points(face).expect("exact points")).expect("a plane");
            let direction = plane_direction(&plane).expect("an axial face");
            (direction, face.surface.texture.clone())
        })
        .collect()
}

#[test]
fn each_shape_reads_back_exactly_and_adds_only_its_brushes() {
    let before = map(&[
        worldspawn(&[plain([-512.0; 3], [-448.0; 3])]),
        entity(
            1,
            &[("classname", "light"), ("origin", "-480 -480 -400")],
            &[],
        ),
    ]);
    let ramp = {
        let points = [
            "0,0,0",
            "192,0,0",
            "0,64,0",
            "192,64,0",
            "192,0,64",
            "192,64,64",
        ];
        hull(&points.map(at)).expect("a ramp").0
    };
    let pyramid = ["0,0,0", "64,0,0", "0,64,0", "64,64,0", "32,32,48"];
    let cases: Vec<(&str, Vec<&str>, Vec<Solid>)> = vec![
        (
            "box",
            vec!["0,0,0..128,64,96.5", "--grid", "0.5"],
            vec![cuboid("0,0,0", "128,64,96.5")],
        ),
        (
            "convex",
            pyramid.to_vec(),
            vec![hull(&pyramid.map(at)).expect("a pyramid").0],
        ),
        ("ramp", vec!["0,0,0..192,64,64", "--rise", "+x"], vec![ramp]),
        (
            "stairs",
            vec!["0,0,0..64,96,48", "--rise", "-y", "--steps", "3"],
            vec![
                cuboid("0,0,0", "64,32,48"),
                cuboid("0,32,0", "64,64,32"),
                cuboid("0,64,0", "64,96,16"),
            ],
        ),
        (
            "room",
            vec!["0,0,0..256,128,96", "--wall", "16"],
            vec![
                cuboid("-16,-16,-16", "272,144,0"),
                cuboid("-16,-16,96", "272,144,112"),
                cuboid("-16,-16,0", "0,144,96"),
                cuboid("256,-16,0", "272,144,96"),
                cuboid("0,-16,0", "256,0,96"),
                cuboid("0,128,0", "256,144,96"),
            ],
        ),
    ];
    for (shape, args, expected) in cases {
        let bench = Bench::new(&before);
        let mut all = args.clone();
        all.extend(["--texture", "rock"]);
        ok(&brush(&bench, shape, &all));
        let after = bench.text();
        let lines = inserted(&before, &after);
        let faces: usize = expected.iter().map(|solid| solid.planes.len() + 3).sum();
        assert_eq!(lines.len(), faces, "{shape}: {lines:?}");
        assert!(lines[0].starts_with("// brush 1"), "{shape}: {lines:?}");
        let document = parse(&after);
        assert_same(&solids(&document.entities[0])[1..], &expected);
        assert_eq!(document.print(), after, "{shape}: parse and print");
    }

    // The cylinder: TrenchBroom's rim, snapped, read back as written.
    let bench = Bench::new(&before);
    ok(&brush(
        &bench,
        "cylinder",
        &["0,0,0..64,64,128", "--sides", "8", "--texture", "rock"],
    ));
    let after = bench.text();
    assert_eq!(inserted(&before, &after).len(), 13);
    let written = solids(&parse(&after).entities[0]).remove(1);
    let rim = [
        "32,0", "55,9", "64,32", "55,55", "32,64", "9,55", "0,32", "9,9",
    ];
    let points: Vec<Point> = ["0", "128"]
        .iter()
        .flat_map(|z| rim.iter().map(move |xy| at(&format!("{xy},{z}"))))
        .collect();
    assert_same(&[written], &[hull(&points).expect("a prism").0]);
}

#[test]
fn box_flat_refuses_thin_writes_and_corner_order_is_free() {
    let before = map(&[worldspawn(&[])]);
    let bench = Bench::new(&before);
    refuses(
        &bench,
        "box",
        &["0,0,0..64,0,64", "--texture", "rock"],
        1,
        &["flat"],
    );
    ok(&brush(
        &bench,
        "box",
        &["0,0,0..64,64,1", "--texture", "rock"],
    ));
    let forward = bench.text();
    let other = Bench::new(&before);
    ok(&brush(
        &other,
        "box",
        &["64,0,1..0,64,0", "--texture", "rock"],
    ));
    assert_eq!(other.text(), forward);
}

#[test]
fn convex_coplanar_refuses_off_plane_passes_and_interior_point_is_noted() {
    let bench = Bench::new(&map(&[worldspawn(&[])]));
    let floor = ["0,0,0", "64,0,0", "0,64,0", "64,64,0"];
    let mut args: Vec<&str> = floor.to_vec();
    args.extend(["--texture", "rock"]);
    refuses(&bench, "convex", &args, 1, &[]);

    args.insert(4, "32,32,64");
    ok(&brush(&bench, "convex", &args));

    let bench = Bench::new(&map(&[worldspawn(&[])]));
    args.insert(5, "32,32,8");
    args.push("--json");
    let output = brush(&bench, "convex", &args);
    ok(&output);
    let notes = json(&output)["notes"].to_string();
    assert!(notes.contains("32,32,8"), "{notes}");
    let written = solids(&parse(&bench.text()).entities[0]);
    assert_eq!(written[0].vertices().len(), 5);
}

#[test]
fn stairs_and_cylinders_refuse_what_the_grid_cannot_hold() {
    let bench = Bench::new(&map(&[worldspawn(&[])]));
    let stairs = |steps: &'static str, grid: &'static str| {
        vec![
            "0,0,0..96,64,64",
            "--rise",
            "+x",
            "--steps",
            steps,
            "--texture",
            "rock",
            "--grid",
            grid,
        ]
    };
    // A rise of 64 / 3 per step.
    refuses(&bench, "stairs", &stairs("3", "1"), 1, &["off grid 1"]);
    refuses(
        &bench,
        "stairs",
        &stairs("3", "none"),
        1,
        &["needs vertex", "no number in a map states exactly"],
    );
    ok(&brush(&bench, "stairs", &stairs("1", "1")));
    assert_same(
        &solids(&parse(&bench.text()).entities[0]),
        &[cuboid("0,0,0", "96,64,64")],
    );

    let bench = Bench::new(&map(&[worldspawn(&[])]));
    refuses(
        &bench,
        "cylinder",
        &["0,0,0..4,4,8", "--sides", "16", "--texture", "rock"],
        1,
        &["16-sided cylinder", "loses a side"],
    );
    refuses(
        &bench,
        "cylinder",
        &[
            "0,0,0..64,64,8",
            "--sides",
            "8",
            "--texture",
            "rock",
            "--grid",
            "none",
        ],
        1,
        &["needs vertex", "no number in a map states exactly"],
    );
}

#[test]
fn room_slabs_tile_the_shell_exactly() {
    let bench = Bench::new(&map(&[worldspawn(&[])]));
    ok(&brush(
        &bench,
        "room",
        &["0,0,0..256,192,128", "--wall", "8", "--texture", "rock"],
    ));
    let slabs = solids(&parse(&bench.text()).entities[0]);
    assert_eq!(slabs.len(), 6);
    let inner = cuboid("0,0,0", "256,192,128");
    let outer = cuboid("-8,-8,-8", "264,200,136");
    for (index, slab) in slabs.iter().enumerate() {
        assert!(slab.within(&outer), "slab {index} leaves the shell");
        assert!(
            slab.intersection(&inner).is_none(),
            "slab {index} enters the room"
        );
        for other in &slabs[index + 1..] {
            assert!(slab.intersection(other).is_none(), "slabs overlap");
        }
    }
    let total = slabs.iter().fold(Q::zero(), |sum, slab| sum + &slab.volume);
    assert_eq!(total, &outer.volume - &inner.volume);
    // Floor and ceiling over the outer extent; the walls between them.
    assert!(slabs[0].same_as(&cuboid("-8,-8,-8", "264,200,0")));
    assert!(slabs[1].same_as(&cuboid("-8,-8,128", "264,200,136")));
    for wall in &slabs[2..] {
        for vertex in wall.vertices() {
            assert!(vertex.0[2] >= q(0) && vertex.0[2] <= q(128));
        }
    }
}

#[test]
fn textures_by_normal_dialect_by_majority_and_unwritable_names() {
    let valve = map(&[worldspawn(&[plain([512.0; 3], [576.0; 3])])]);
    let bench = Bench::new(&valve);
    refuses(&bench, "box", &["0,0,0..64,64,64"], 2, &["--texture"]);
    ok(&brush(
        &bench,
        "box",
        &["0,0,0..64,64,64", "--texture", "rock", "+z=sky", "-x=trim"],
    ));
    let document = parse(&bench.text());
    for (direction, texture) in face_textures(&document, 0, 1) {
        let expected = match direction {
            (2, true) => "sky",
            (0, false) => "trim",
            _ => "rock",
        };
        assert_eq!(texture, expected, "{direction:?}");
    }
    assert!(
        document.entities[0].brushes[1]
            .faces
            .iter()
            .all(|face| face.surface.states_axes())
    );

    // No face, or as many Standard faces as Valve: Standard.
    let tie = map(&[worldspawn(&[
        plain([512.0; 3], [576.0; 3]),
        standard([640.0; 3], [704.0; 3]),
    ])]);
    for text in [map(&[worldspawn(&[])]), tie] {
        let bench = Bench::new(&text);
        ok(&brush(
            &bench,
            "box",
            &["0,0,0..64,64,64", "--texture", "rock"],
        ));
        let document = parse(&bench.text());
        let new = document.entities[0].brushes.last().expect("the new brush");
        assert!(
            new.faces.iter().all(|face| !face.surface.states_axes()),
            "{}",
            bench.text()
        );
        assert!(
            bench.text().contains(" rock 0 0 0 1 1\n"),
            "{}",
            bench.text()
        );
    }

    let bench = Bench::new(&valve);
    for args in [
        ["0,0,0..64,64,64", "--texture", "a\"b", "+z=sky"],
        ["0,0,0..64,64,64", "--texture", "rock", "+z=a\"b"],
    ] {
        refuses(&bench, "box", &args, 2, &["double quote"]);
    }
    // A per-face name is named by its word, and is a bad argument before
    // the map is read.
    refuses(
        &bench,
        "box",
        &["0,0,0..64,64,64", "--texture", "rock", "+z=a\"b"],
        2,
        &["brush box: `+z=a\"b`: texture `a\"b` holds a double quote"],
    );
    let mut missing = Bench::new(&valve);
    missing.path = format!("{}.missing", missing.path);
    let output = brush(
        &missing,
        "box",
        &["0,0,0..64,64,64", "--texture", "rock", "-x=a\"b"],
    );
    assert_eq!(output.code, 2, "{output:?}");
    assert!(output.stderr.contains("`-x=a\"b`"), "{}", output.stderr);
}

#[test]
fn new_brushes_follow_their_containers_last_brush() {
    let before = map(&[
        worldspawn(&[plain([-64.0; 3], [0.0; 3])]),
        entity(
            1,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_layer"),
                ("_tb_name", "upper"),
                ("_tb_id", "2"),
            ],
            &[plain([0.0, 0.0, 512.0], [64.0, 64.0, 576.0])],
        ),
        entity(
            2,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_group"),
                ("_tb_name", "crates"),
                ("_tb_id", "1"),
            ],
            &[plain([256.0, 0.0, 0.0], [320.0, 64.0, 64.0])],
        ),
        entity(
            3,
            &[
                ("classname", "func_wall"),
                ("label", "door"),
                ("speed", "100"),
            ],
            &[plain([512.0, 0.0, 0.0], [528.0, 64.0, 128.0])],
        ),
        entity(4, &[("classname", "light"), ("origin", "0 0 256")], &[]),
    ]);
    let new = cuboid("128,128,0", "192,192,64");
    for (into, entity) in [
        (None, 0),
        (Some("layer#2"), 1),
        (Some("group#1"), 2),
        (Some("label:door"), 3),
    ] {
        let bench = Bench::new(&before);
        let mut args = vec!["128,128,0..192,192,64", "--texture", "rock"];
        if let Some(into) = into {
            args.extend(["--into", into]);
        }
        ok(&brush(&bench, "box", &args));
        let after = bench.text();
        assert_eq!(inserted(&before, &after).len(), 9, "{into:?}");
        let (old, document) = (parse(&before), parse(&after));
        for (index, (was, now)) in old.entities.iter().zip(&document.entities).enumerate() {
            assert_eq!(
                was.properties, now.properties,
                "{into:?}: entity {index} keys"
            );
            let grew = now.brushes.len() - was.brushes.len();
            assert_eq!(
                grew,
                usize::from(index == entity),
                "{into:?}: entity {index}"
            );
        }
        let held = solids(&document.entities[entity]);
        assert!(held.last().expect("a brush").same_as(&new), "{into:?}");
    }

    let bench = Bench::new(&before);
    refuses(
        &bench,
        "box",
        &[
            "0,0,0..64,64,64",
            "--texture",
            "rock",
            "--into",
            "class:light",
        ],
        1,
        &["--into takes a group, a layer or a brush entity"],
    );
}

/// A locked or open region `vault` spanning 0..128 on every axis.
fn vault(locked: bool) -> String {
    let mut keys = vec![("classname", "map_region"), ("name", "vault")];
    if locked {
        keys.push(("locked", "1"));
    }
    map(&[
        worldspawn(&[]),
        entity(1, &keys, &[plain([0.0; 3], [128.0; 3])]),
    ])
}

#[test]
fn locks_refuse_overlap_pass_contact_and_force_flags() {
    let bench = Bench::new(&vault(true));
    refuses(
        &bench,
        "box",
        &["100,0,0..164,64,64", "--texture", "rock"],
        1,
        &["locked region `vault`", "--force-lock"],
    );
    ok(&brush(
        &bench,
        "box",
        &["128,0,0..192,64,64", "--texture", "rock"],
    ));

    let output = brush(
        &bench,
        "box",
        &[
            "100,0,0..164,64,64",
            "--texture",
            "rock",
            "--force-lock",
            "--json",
        ],
    );
    ok(&output);
    let notes = json(&output)["notes"].to_string();
    assert!(
        notes.contains("locked region `vault`") && notes.contains("--force-lock"),
        "{notes}"
    );
    assert_eq!(parse(&bench.text()).entities[0].brushes.len(), 2);

    // Into the locked region itself: no flag reaches it.
    for force in [false, true] {
        let mut args = vec![
            "0,0,256..64,64,320",
            "--texture",
            "rock",
            "--into",
            "region:vault",
        ];
        if force {
            args.push("--force-lock");
        }
        refuses(
            &bench,
            "box",
            &args,
            1,
            &["belongs to locked region `vault`"],
        );
    }
    let open = Bench::new(&vault(false));
    ok(&brush(
        &open,
        "box",
        &[
            "0,0,256..64,64,320",
            "--texture",
            "rock",
            "--into",
            "region:vault",
        ],
    ));
    assert_eq!(parse(&open.text()).entities[1].brushes.len(), 2);
}

#[test]
fn off_grid_vertices_refuse_by_name_unless_the_grid_holds_them() {
    // The existing brush is off grid; it does not block.
    let before = map(&[worldspawn(&[plain([-64.0; 3], [0.25; 3])])]);
    let bench = Bench::new(&before);
    refuses(
        &bench,
        "box",
        &["0,0,0..64,64,64.5", "--texture", "rock"],
        1,
        &["vertex 0,0,64.5 lies off grid 1"],
    );
    for grid in ["0.5", "none"] {
        let bench = Bench::new(&before);
        ok(&brush(
            &bench,
            "box",
            &["0,0,0..64,64,64.5", "--texture", "rock", "--grid", grid],
        ));
    }
    ok(&brush(
        &bench,
        "box",
        &["0,0,0..64,64,64", "--texture", "rock"],
    ));
}

/// The point-only link `lamps` in two unturned instances, each holding a
/// projectile trap at each of the given origins; the second placed 200.2
/// along x, as TrenchBroom records it.
fn lamps(first: &[&str], second: &[&str]) -> String {
    let group = |number: usize, id: &str| {
        let mut keys = vec![
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_name", "lamps"),
            ("_tb_id", id),
            ("_tb_linked_group_id", "lamps"),
        ];
        if id == "2" {
            keys.push(("_tb_transformation", "1 0 0 200.2 0 1 0 0 0 0 1 0 0 0 0 1"));
        }
        entity(number, &keys, &[])
    };
    let trap = |number: usize, origin: &str, group: &str| {
        entity(
            number,
            &[
                ("classname", "projectile_trap"),
                ("origin", origin),
                ("angles", "0 0 0"),
                ("_tb_group", group),
            ],
            &[],
        )
    };
    let mut entities = vec![worldspawn(&[]), group(1, "1")];
    let mut number = 2;
    for origin in first {
        entities.push(trap(number, origin, "1"));
        number += 1;
    }
    entities.push(group(number, "2"));
    for origin in second {
        number += 1;
        entities.push(trap(number, origin, "2"));
    }
    map(&entities)
}

#[test]
fn into_a_point_only_link_moves_by_the_exact_origin_difference() {
    let bench = Bench::new(&lamps(&["616.1 0 8"], &["816.3 0 8"]));
    ok(&brush(
        &bench,
        "box",
        &[
            "600,0,0..632,32,32",
            "--texture",
            "rock",
            "--into",
            "group#1",
            "--grid",
            "0.1",
        ],
    ));
    let document = parse(&bench.text());
    assert_same(
        &solids(&document.entities[1]),
        &[cuboid("600,0,0", "632,32,32")],
    );
    assert_same(
        &solids(&document.entities[3]),
        &[cuboid("800.2,0,0", "832.2,32,32")],
    );

    // One trap moves 200.2, the other 200.205: within the copy proof's
    // slack, but no one translation carries both.
    let bench = Bench::new(&lamps(
        &["616.1 0 8", "0 64 8"],
        &["816.3 0 8", "200.205 64 8"],
    ));
    refuses(
        &bench,
        "box",
        &[
            "600,0,0..632,32,32",
            "--texture",
            "rock",
            "--into",
            "group#1",
            "--grid",
            "none",
        ],
        1,
        &["no exact motion", "link:lamps"],
    );
    // Stairs add one brush per step; the link refuses once.
    let output = brush(
        &bench,
        "stairs",
        &[
            "600,0,0..632,32,32",
            "--rise",
            "+x",
            "--steps",
            "4",
            "--texture",
            "rock",
            "--into",
            "group#1",
            "--grid",
            "none",
        ],
    );
    assert_eq!(output.code, 1, "{output:?}");
    assert_eq!(
        output.stderr.matches("no exact motion").count(),
        1,
        "{}",
        output.stderr
    );
}

#[test]
fn exponent_and_unstatable_coordinates_are_bad_arguments() {
    let bench = Bench::new(&map(&[worldspawn(&[])]));
    for typed in ["1e2,0,0..64,64,64", "100.00000000000000001,0,0..0,64,64"] {
        refuses(&bench, "box", &[typed, "--texture", "rock"], 2, &[]);
    }
}

#[test]
fn unknown_texture_warns_and_dry_run_prints_the_same_report() {
    let before = map(&[worldspawn(&[])]);
    let bench = Bench::new(&before);
    let args = ["0,0,0..64,64,64", "--texture", "made_up", "--json"];
    let mut dry_args = args.to_vec();
    dry_args.push("--dry-run");
    let dry = brush(&bench, "box", &dry_args);
    ok(&dry);
    assert_eq!(bench.text(), before);
    let real = brush(&bench, "box", &args);
    ok(&real);
    assert!(bench.text().contains(" made_up "), "{}", bench.text());
    let (mut dry, mut real) = (json(&dry), json(&real));
    assert!(real["warnings"].to_string().contains("made_up"), "{real}");
    for value in [&mut dry, &mut real] {
        let object = value.as_object_mut().expect("an object");
        object.remove("dry_run");
        object.remove("written");
    }
    assert_eq!(dry, real);
}

/// Link `booth` in two instances 200 apart along x, each a 32-unit cube;
/// the second inside locked region `vault`.
fn booths() -> String {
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
        entity(
            number,
            &keys,
            &[plain([at, 0.0, 0.0], [at + 32.0, 32.0, 32.0])],
        )
    };
    map(&[
        worldspawn(&[]),
        group(1, "1", 0.0, None),
        group(2, "2", 200.0, Some("1 0 0 200 0 1 0 0 0 0 1 0 0 0 0 1")),
        entity(
            3,
            &[
                ("classname", "map_region"),
                ("name", "vault"),
                ("locked", "1"),
            ],
            &[plain([192.0, -64.0, -64.0], [320.0, 128.0, 128.0])],
        ),
    ])
}

#[test]
fn a_linked_copy_in_a_locked_region_refuses_and_force_writes_every_instance() {
    let bench = Bench::new(&booths());
    let args = ["0,0,32..32,32,48", "--texture", "rock", "--into", "group#1"];
    refuses(
        &bench,
        "box",
        &args,
        1,
        &["in linked instance 'group#2'", "locked region `vault`"],
    );
    let mut forced = args.to_vec();
    forced.extend(["--force-lock", "--json"]);
    let output = brush(&bench, "box", &forced);
    ok(&output);
    let notes = json(&output)["notes"].to_string();
    assert!(
        notes.contains("group#2") && notes.contains("--force-lock"),
        "{notes}"
    );
    let document = parse(&bench.text());
    assert_same(
        &solids(&document.entities[1])[1..],
        &[cuboid("0,0,32", "32,32,48")],
    );
    assert_same(
        &solids(&document.entities[2])[1..],
        &[cuboid("200,0,32", "232,32,48")],
    );
}

/// Link `stall` in two instances, each a 32-unit cube, the second `shift`
/// along x: Valve, or Standard when `standard_faces`. With `movers`, each
/// instance also holds a mover whose `origin` key reads the same in both:
/// moving an instance leaves a brush entity's origin where it is.
fn stalls(shift: f64, standard_faces: bool, movers: bool) -> String {
    let cube = |low: [f64; 3], high: [f64; 3]| {
        if standard_faces {
            standard(low, high)
        } else {
            plain(low, high)
        }
    };
    let transform = format!("1 0 0 {shift} 0 1 0 0 0 0 1 0 0 0 0 1");
    let group = |number: usize, id: &str, at: f64| {
        let mut keys = vec![
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_name", "stall"),
            ("_tb_id", id),
            ("_tb_linked_group_id", "stall"),
        ];
        if id == "2" {
            keys.push(("_tb_transformation", transform.as_str()));
        }
        entity(
            number,
            &keys,
            &[cube([at, 0.0, 0.0], [at + 32.0, 32.0, 32.0])],
        )
    };
    let mover = |number: usize, id: &str, at: f64| {
        entity(
            number,
            &[
                ("classname", "kinematic_mover"),
                ("origin", "16 80 16"),
                ("_tb_group", id),
            ],
            &[cube([at, 64.0, 0.0], [at + 32.0, 96.0, 32.0])],
        )
    };
    let mut entities = vec![worldspawn(&[]), group(1, "1", 0.0), group(2, "2", shift)];
    if movers {
        entities.extend([mover(3, "1", 0.0), mover(4, "2", shift)]);
    }
    map(&entities)
}

/// `brush`'s face lines as written.
fn face_lines(brush: &Brush) -> Vec<String> {
    brush
        .faces
        .iter()
        .map(|face| face_line(face, "\n"))
        .collect()
}

#[test]
fn into_a_link_a_fraction_apart_lands_in_each_instance_with_texture_lock() {
    // `x = 0` and its copy `x = 200.5` reduce to normals of different
    // lengths; the translation still solves.
    let bench = Bench::new(&stalls(200.5, true, false));
    ok(&brush(
        &bench,
        "box",
        &[
            "0,0,32..32,32,48",
            "--texture",
            "rock",
            "--into",
            "group#1",
            "--grid",
            "0.5",
        ],
    ));
    let document = parse(&bench.text());
    assert_same(
        &solids(&document.entities[1])[1..],
        &[cuboid("0,0,32", "32,32,48")],
    );
    assert_same(
        &solids(&document.entities[2])[1..],
        &[cuboid("200.5,0,32", "232.5,32,48")],
    );
    // The copy's faces are the selected brush's as `move` carries them, not
    // fresh default alignment: Standard offsets along x shift by the half
    // unit, wrapped by the unknown texture's one texel.
    let (selected, copy) = (
        &document.entities[1].brushes[1],
        &document.entities[2].brushes[1],
    );
    let mut twin = selected.clone();
    transform_brush(
        &mut twin,
        &Motion::shift(DVec3::new(200.5, 0.0, 0.0)),
        |_| NOT_FOUND,
    );
    assert_eq!(face_lines(copy), face_lines(&twin));
    assert!(
        copy.faces
            .iter()
            .any(|face| face.surface.fields.first() == Some(&SurfaceField::Number(-0.5))),
        "{:?}",
        face_lines(copy)
    );
}

#[test]
fn a_brush_entitys_origin_key_does_not_pin_its_link() {
    let before = stalls(200.0, false, true);
    let bench = Bench::new(&before);
    ok(&brush(
        &bench,
        "box",
        &["0,0,32..32,32,48", "--texture", "rock", "--into", "group#1"],
    ));
    let document = parse(&bench.text());
    assert_same(
        &solids(&document.entities[2])[1..],
        &[cuboid("200,0,32", "232,32,48")],
    );

    // A reshape of the mover's brush lands in both movers.
    let bench = Bench::new(&before);
    ok(&bench.run("push", &["brush[0,64,0..32,96,32]:+z", "16"]));
    let document = parse(&bench.text());
    assert_same(
        &solids(&document.entities[3]),
        &[cuboid("0,64,0", "32,96,48")],
    );
    assert_same(
        &solids(&document.entities[4]),
        &[cuboid("200,64,0", "232,96,48")],
    );
}

/// A new brush carried into a linked copy wraps the copy's offsets by its
/// texture's size, by one texel for a texture not found, and warns of it,
/// naming the texture, as `move` does.
#[test]
fn a_linked_carry_by_a_texture_not_found_warns() {
    let bench = Bench::new(&stalls(64.0, false, false));
    let output = brush(
        &bench,
        "box",
        &[
            "0,0,32..32,32,48",
            "--texture",
            "rock",
            "--into",
            "group#1",
            "--json",
        ],
    );
    ok(&output);
    let warnings = json(&output)["warnings"].to_string();
    assert!(
        warnings.contains(
            "texture `rock` is not found under the map's textures folder, so its offsets wrap by 1"
        ),
        "{warnings}"
    );
}

/// Every shape made in one instance lands in a quarter-turned and a mirrored
/// one, whichever instance `--into` names: there it stands as typed, its
/// textures by the typed axes, and each other instance holds it carried,
/// solid for solid and texel for texel.
#[test]
fn every_shape_lands_in_turned_instances() {
    let placements = [quarter(), mirror()];
    let points = [("light", "8 8 72"), ("player_spawn", "200 80 40")];
    let text = rooms(&[block(), wedge()], &points, &placements, &[]);
    let shapes: [(&str, &[&str]); 6] = [
        ("box", &["8,20,64..40,30,71"]),
        (
            "convex",
            &["3,5,64", "40,9,64", "11,50,64", "7,13,90", "30,20,80"],
        ),
        ("ramp", &["8,20,64..72,30,96", "--rise", "-x"]),
        (
            "stairs",
            &["8,20,64..32,30,88", "--rise", "+y", "--steps", "2"],
        ),
        (
            "cylinder",
            &["8,20,64..72,68,96", "--axis", "x", "--sides", "6"],
        ),
        ("room", &["8,20,64..72,30,96", "--wall", "4"]),
    ];
    for (shape, words) in shapes {
        for (instance, group) in ["group#1", "group#2", "group#3"].into_iter().enumerate() {
            let words = [
                words,
                &["--texture", "kit/d", "+x=kit/a", "-y=kit/b", "+z=kit/c"],
            ]
            .concat();
            // The same shape in the world, beside no link.
            let alone = Bench::new(&map(&[worldspawn(&[plain([0.0; 3], [8.0; 3])])]));
            ok(&brush(&alone, shape, &words));
            let alone = parse(&alone.text());

            let (_root, bench) = in_mod(&text, &TEXTURES);
            ok(&brush(
                &bench,
                shape,
                &[&words[..], &["--into", group]].concat(),
            ));
            let after = bench.text();
            assert_exact_instances(&after, points.len(), &placements);
            let document = parse(&after);
            let entity = &document.entities[1 + instance * (points.len() + 1)];
            let made = &entity.brushes[2..];
            let expected = &alone.entities[0].brushes[1..];
            assert_same(&solids(entity)[2..], &solids(&alone.entities[0])[1..]);
            for (made, expected) in made.iter().zip(expected) {
                assert_eq!(face_lines(made), face_lines(expected), "{shape} in {group}");
            }
        }
    }
}
