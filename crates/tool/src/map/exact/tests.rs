use num_bigint::BigInt;

use super::{ExactMotion, Plane, Point, Q, Solid, Unsound, decimal, printed};
use crate::map::document::Document;
use crate::map::test_maps::{HEADER, cuboid};

fn q(numerator: i64, denominator: i64) -> Q {
    Q::new(BigInt::from(numerator), BigInt::from(denominator))
}

/// The first brush of a map holding `faces` as worldspawn's only brush.
fn brush(faces: &str) -> crate::map::document::Brush {
    let text = format!("{HEADER}{{\n\"classname\" \"worldspawn\"\n{{\n{faces}}}\n}}\n");
    let document = Document::parse(text).expect("the map parses");
    document.entities[0].brushes[0].clone()
}

#[test]
fn decimal_reads_the_digits_written_and_refuses_exponents_where_typed() {
    assert_eq!(decimal("37.9995", false), Some(q(379_995, 10_000)));
    assert_eq!(decimal("-.5", false), Some(q(-1, 2)));
    assert_eq!(decimal("1e-05", true), Some(q(1, 100_000)));
    assert_eq!(decimal("1e-05", false), None);
    // A double would read this as 100; the decimal does not.
    assert_ne!(decimal("100.00000000000000001", false), Some(q(100, 1)));
    for bad in ["", "-", ".", "inf", "nan", "1.2.3", "0x10"] {
        assert_eq!(decimal(bad, true), None, "{bad}");
    }
}

#[test]
fn decimal_bounds_the_exponent_so_a_huge_one_cannot_hang() {
    assert_eq!(decimal("0e-999999999", true), None);
    assert_eq!(decimal("1e999999999", true), None);
    assert_eq!(decimal("0e999999999", true), None);
    assert!(decimal("1e-300", true).is_some());
}

#[test]
fn printed_states_a_value_only_when_the_written_number_reads_back_as_it() {
    assert_eq!(printed(&q(75, 2)).as_deref(), Some("37.5"));
    assert_eq!(printed(&q(-1, 1)).as_deref(), Some("-1"));
    assert_eq!(printed(&q(1, 100_000)).as_deref(), Some("1e-05"));
    // 33.33…: no terminating decimal.
    assert_eq!(printed(&q(100, 3)), None);
    // A decimal with more digits than a double keeps.
    let long = decimal("100.00000000000000001", false).expect("a decimal");
    assert_eq!(printed(&long), None);
}

#[test]
fn exact_reading_finds_a_boxs_volume_and_every_face() {
    let solid = Solid::of_brush(&brush(&cuboid(
        [0.0, 0.0, 0.0],
        [512.0, 16.0, 192.0],
        ["wall"; 6],
    )))
    .expect("a box is sound");
    assert_eq!(solid.volume, q(512 * 16 * 192, 1));
    assert_eq!(solid.vertices().len(), 8);
    assert!(solid.faces.iter().all(|face| face.len() == 4));
}

#[test]
fn exact_reading_keeps_decimal_coordinates_exact() {
    // A wedge whose sloped face rises 48 over 128, at a decimal offset.
    let faces = "\
( 0.1 0 16 ) ( 1.1 0 16 ) ( 0.1 1 16 ) floor 0 0 0 1 1
( 128.1 0 16 ) ( 128.1 0 17 ) ( 128.1 1 16 ) wall 0 0 0 1 1
( 0.1 0 16 ) ( 0.1 0 17 ) ( 1.1 0 16 ) wall 0 0 0 1 1
( 0.1 64 16 ) ( 1.1 64 16 ) ( 0.1 64 17 ) wall 0 0 0 1 1
( 0.1 0 16 ) ( 0.1 64 16 ) ( 128.1 0 64 ) slope 0 0 0 1 1
";
    let solid = Solid::of_brush(&brush(faces)).expect("a wedge is sound");
    // Half of 128 × 64 × 48.
    assert_eq!(solid.volume, q(128 * 64 * 48 / 2, 1));
    assert!(
        solid
            .vertices()
            .iter()
            .any(|vertex| vertex.0[0] == q(1281, 10))
    );
}

#[test]
fn exact_reading_names_why_a_brush_is_not_a_closed_solid() {
    let box_faces = cuboid([0.0; 3], [64.0; 3], ["wall"; 6]);
    let mut lines: Vec<&str> = box_faces.lines().collect();

    // Without its top the box is open.
    let open: String = lines
        .iter()
        .enumerate()
        .filter(|&(index, _)| index != 3)
        .map(|(_, line)| format!("{line}\n"))
        .collect();
    assert_eq!(Solid::of_brush(&brush(&open)).err(), Some(Unsound::Open));

    // A second line on the top's plane.
    let top = lines[3];
    lines.push(top);
    let repeated: String = lines.iter().map(|line| format!("{line}\n")).collect();
    assert_eq!(
        Solid::of_brush(&brush(&repeated)).err(),
        Some(Unsound::Repeated { face: 6, first: 3 })
    );

    // A plane above the top touches nothing.
    lines.pop();
    let above = "( 0 0 80 ) ( 0 1 80 ) ( 1 0 80 ) wall 0 0 0 1 1";
    lines.push(above);
    let redundant: String = lines.iter().map(|line| format!("{line}\n")).collect();
    assert_eq!(
        Solid::of_brush(&brush(&redundant)).err(),
        Some(Unsound::NoFace { face: 6 })
    );
}

/// An exact point from whole numbers.
fn p(x: i64, y: i64, z: i64) -> super::Point {
    super::Point([q(x, 1), q(y, 1), q(z, 1)])
}

fn exact_box(min: [f64; 3], max: [f64; 3]) -> Solid {
    Solid::of_brush(&brush(&cuboid(min, max, ["wall"; 6]))).expect("a box is sound")
}

#[test]
fn split_conserves_volume_and_drops_planes_the_cut_leaves_behind() {
    let wall = exact_box([0.0, 0.0, 16.0], [512.0, 16.0, 192.0]);
    let cut = super::Plane::axial(0, &q(400, 1));
    let (back, front) = wall.split(&cut);
    let (back, front) = (back.expect("a back piece"), front.expect("a front piece"));
    assert_eq!(&back.volume + &front.volume, wall.volume);
    assert_eq!((back.planes.len(), front.planes.len()), (6, 6));
    assert!(
        front
            .vertices()
            .iter()
            .all(|vertex| vertex.0[0] >= q(400, 1))
    );

    // A plane on a face, or past the brush, leaves it whole on one side.
    let on_face = super::Plane::axial(0, &q(512, 1));
    assert_eq!(wall.side(&on_face), super::Side::Back);
    assert!(wall.split(&on_face).1.is_none());
}

#[test]
fn overlap_needs_volume_and_containment_reads_every_vertex() {
    let wall = exact_box([0.0, 0.0, 16.0], [512.0, 16.0, 192.0]);
    let doorway = exact_box([224.0, 0.0, 16.0], [288.0, 16.0, 112.0]);
    let touching = exact_box([0.0, 16.0, 16.0], [64.0, 32.0, 64.0]);
    assert_eq!(
        wall.intersection(&doorway).map(|overlap| overlap.volume),
        Some(doorway.volume.clone())
    );
    assert!(doorway.within(&wall));
    assert!(!wall.within(&doorway));
    assert!(wall.intersection(&touching).is_none());
}

#[test]
fn hull_drops_points_inside_or_within_a_face() {
    let mut points = vec![
        p(256, 64, 16),
        p(320, 64, 16),
        p(320, 128, 16),
        p(256, 128, 16),
        p(256, 64, 48),
        p(256, 128, 48),
    ];
    // Within the floor face, then inside.
    points.push(p(288, 96, 16));
    points.push(p(260, 96, 20));
    let (solid, dropped) = super::hull(&points).expect("a wedge");
    assert_eq!(dropped, vec![6, 7]);
    assert_eq!(solid.planes.len(), 5);
    // Four points in one plane bound nothing.
    assert!(super::hull(&points[..4]).is_err());
}

#[test]
fn written_faces_print_exactly_and_refuse_a_face_no_printed_number_states() {
    let wall = exact_box([0.0, 0.0, 16.0], [512.0, 16.0, 192.0]);
    let surface = |_: &super::Plane, points: &[glam::DVec3; 3]| {
        super::new_surface(
            "wall",
            crate::map::dialect::Dialect::Standard,
            points,
            &crate::map::edit::new_face::BUILT_IN,
        )
    };
    let faces = super::faces(&wall, &[], surface).expect("a box prints");
    let lines: String = faces
        .iter()
        .map(|face| crate::map::style::face_line(face, "\n"))
        .collect();
    let read = Solid::of_brush(&brush(&lines)).expect("the written box reads back");
    assert!(read.same_as(&wall));

    // A cut at a third of a unit leaves a vertex no number states.
    let cut = super::Plane::axial(0, &q(1, 3));
    let (piece, _) = wall.split(&cut);
    let error = super::faces(&piece.expect("a piece"), &[], surface).expect_err("unprintable");
    assert_eq!(error.vertex.0[0], q(1, 3));
}

/// Every signed permutation of the axes carries a solid as it carries its
/// vertices: the planes are those of the moved vertices, outward, and the
/// inverse brings the solid back.
#[test]
fn an_exact_motion_carries_planes_as_it_carries_points() {
    let solid = Solid::of_brush(&brush(&crate::map::test_maps::planes_brush(
        &[
            ([-1.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
            ([0.0, -1.0, 0.0], [0.0, 0.0, 0.0]),
            ([0.0, 0.0, -1.0], [0.0, 0.0, 0.0]),
            ([1.0, 0.0, 0.0], [32.0, 0.0, 0.0]),
            ([1.0, 1.0, 0.0], [32.0, 16.0, 0.0]),
            ([0.0, 0.0, 1.0], [0.0, 0.0, 8.0]),
        ],
        "wall",
    )));
    let solid = solid.expect("a prism is sound");
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    let mut mirrors = 0;
    for order in orders {
        for signs in 0..8 {
            let mut rows = [glam::DVec3::ZERO; 3];
            for (at, row) in rows.iter_mut().enumerate() {
                row[order[at]] = if signs >> at & 1 == 1 { -1.0 } else { 1.0 };
            }
            let linear = glam::DMat3::from_cols(rows[0], rows[1], rows[2]).transpose();
            let motion = ExactMotion::turning(&linear)
                .expect("a signed permutation")
                .shifted_by(Point([q(1, 10), q(-7, 2), q(5, 1)]));
            assert_eq!(motion.approx().rotation, linear);
            assert_eq!(motion.mirrors(), linear.determinant() < 0.0);
            mirrors += usize::from(motion.mirrors());
            let moved = solid.moved(&motion);
            for (plane, face) in moved.planes.iter().zip(&moved.faces) {
                // Counter-clockwise from outside; a face line runs clockwise.
                let line = [face[0].clone(), face[2].clone(), face[1].clone()];
                assert_eq!(Plane::from_points(&line).as_ref(), Some(plane));
            }
            assert!(
                Solid::from_planes(moved.planes.clone())
                    .expect("a rigid copy is sound")
                    .same_as(&moved)
            );
            let motion_back = motion.inverse();
            assert!(moved.moved(&motion_back).same_as(&solid));
        }
    }
    assert_eq!(mirrors, 24);
}

#[test]
fn an_exact_motion_reads_no_other_turn() {
    for degrees in [30.0_f64, 45.0, 89.99] {
        let linear = glam::DMat3::from_rotation_z(degrees.to_radians());
        assert_eq!(ExactMotion::turning(&linear), None, "{degrees}");
    }
    // A quarter turn as a cosine leaves it is one.
    let linear = glam::DMat3::from_rotation_z(90.0_f64.to_radians());
    let motion = ExactMotion::turning(&linear).expect("a quarter turn");
    let x = Point([q(1, 1), q(0, 1), q(0, 1)]);
    assert_eq!(motion.point(&x), Point([q(0, 1), q(1, 1), q(0, 1)]));
}
