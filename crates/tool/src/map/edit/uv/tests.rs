//! TrenchBroom 2026.2's texture-lock tests (`lib/TbMdlLib/test/src/
//! tst_BrushFace.cpp`, with `uvListsEqual` from `test-utils/src/
//! TestUtils.cpp`), ported, with `testCopyUVCoordSystem`, and the Valve 220
//! projection invariant.
//!
//! See: context/lib/testing_guide.md

use glam::{DMat3, DVec3};

use super::copy::copy_uv_coord_system;
use super::paraxial::Paraxial;
use super::{Alignment, WrapStyle, moved_points, parallel, transform, transform_by, uv_coords};
use crate::map::document::{Document, Face, Node, Surface, SurfaceField};
use crate::map::edit::new_face::BUILT_IN;
use crate::map::exact::{Dialect, new_surface};
use crate::map::geometry::{Hull, Plane};
use crate::map::merge::linked::Motion;
use crate::map::query::diff::textures::{NOT_FOUND, Size};
use crate::map::style::face_line;
use crate::map::vm::{self, Mat4, Quat};

const ALMOST_ZERO: f32 = 0.001;

fn face(points: [DVec3; 3], surface: Surface) -> Face {
    Face {
        points,
        surface,
        source: Node {
            lead: String::new(),
            text: None,
        },
    }
}

/// The faces of the one brush in `lines`, face lines as a map holds them.
fn brush_faces(lines: &str) -> Vec<Face> {
    let text = format!("{{\n\"classname\" \"worldspawn\"\n{{\n{lines}}}\n}}\n");
    let document = Document::parse(text).expect("a brush");
    document.entities[0].brushes[0].faces.clone()
}

/// Each face's polygon, in face order.
fn polygons(faces: &[Face]) -> Vec<Vec<DVec3>> {
    let planes: Vec<Option<Plane>> = faces
        .iter()
        .map(|face| Plane::from_points(&face.points))
        .collect();
    let hull = Hull::of(&planes).expect("a closed brush");
    (0..faces.len())
        .map(|line| {
            hull.faces
                .iter()
                .find(|held| held.line == line)
                .expect("every face bounds the brush")
                .polygon
                .clone()
        })
        .collect()
}

/// `BrushFace::center`: the average of the polygon's vertices.
fn centre(polygon: &[DVec3]) -> DVec3 {
    polygon.iter().copied().sum::<DVec3>() / polygon.len() as f64
}

/// TrenchBroom's `BrushBuilder::createCube(128)`: left, right, front, back,
/// top and bottom faces, each with the builder's default alignment.
fn cube(dialect: Dialect) -> Vec<Face> {
    let (min, max) = (DVec3::splat(-64.0), DVec3::splat(64.0));
    let (x, y, z) = (DVec3::X, DVec3::Y, DVec3::Z);
    [
        [min, min + y, min + z],
        [max, max + z, max + y],
        [min, min + z, min + x],
        [max, max + x, max + z],
        [max, max + y, max + x],
        [min, min + x, min + y],
    ]
    .into_iter()
    .map(|points| {
        face(
            points,
            new_surface("testMaterial", dialect, &points, &BUILT_IN),
        )
    })
    .collect()
}

/// `BrushFace::uvCoords`: the face's texture coordinates at `point`,
/// divided by the texture size, in `f32`. A Standard face's axes follow its
/// own points, as `resetUVCoordSystemCache` leaves them.
fn uv(face: &Face, point: DVec3, size: Size) -> [f32; 2] {
    let alignment = Alignment::read(&face.surface).expect("a readable alignment");
    let attributes = alignment.attributes;
    let axes = alignment.axes.unwrap_or_else(|| {
        let normal = vm::Plane::from_points(&face.points)
            .expect("a face plane")
            .normal;
        Paraxial::new(normal, attributes.rotation).axes
    });
    let coords = attributes.offset_sum(uv_coords(axes, point, attributes.scale));
    [coords[0] / size[0] as f32, coords[1] / size[1] as f32]
}

/// `uvCoordsEqual`: equal up to whole texture repeats.
fn uv_coords_equal(a: [f32; 2], b: [f32; 2]) -> bool {
    (0..2).all(|axis| {
        let distance = (a[axis] - b[axis]).abs();
        let remainder = distance - distance.floor();
        remainder.abs() <= ALMOST_ZERO || (remainder - 1.0).abs() <= ALMOST_ZERO
    })
}

/// `uvListsEqual`: the first coordinates equal up to whole repeats, and
/// every other one the same distance from the first.
fn uv_lists_equal(expected: &[[f32; 2]], actual: &[[f32; 2]]) -> bool {
    expected.len() == actual.len()
        && expected.len() >= 3
        && uv_coords_equal(expected[0], actual[0])
        && (1..expected.len()).all(|i| {
            (0..2).all(|axis| {
                let want = expected[i][axis] - expected[0][axis];
                let got = actual[i][axis] - actual[0][axis];
                (want - got).abs() <= ALMOST_ZERO
            })
        })
}

/// `checkAlignmentLockOnWithTransform`: the face moved by `transformation`
/// with lock on has, at each moved vertex, the coordinates the face had at
/// that vertex.
fn lock_keeps_uvs(face: &Face, polygon: &[DVec3], transformation: &Mat4, size: Size) -> bool {
    let before: Vec<[f32; 2]> = polygon.iter().map(|&p| uv(face, p, size)).collect();
    let old = vm::Plane::from_points(&face.points).expect("a face plane");
    let moved = Face {
        points: moved_points(&face.points, &old, transformation),
        surface: transform_by(face, centre(polygon), transformation, size),
        source: face.source.clone(),
    };
    let after: Vec<[f32; 2]> = polygon
        .iter()
        .map(|&p| uv(&moved, transformation.point(p), size))
        .collect();
    uv_lists_equal(&before, &after)
}

fn translation(delta: DVec3) -> Mat4 {
    let mut matrix = Mat4::IDENTITY;
    matrix.0[3] = [delta.x, delta.y, delta.z, 1.0];
    matrix
}

fn scaling(factors: DVec3) -> Mat4 {
    let mut matrix = Mat4::IDENTITY;
    for axis in 0..3 {
        matrix.0[axis][axis] = factors[axis];
    }
    matrix
}

/// `vm::rotation_matrix(roll, pitch, yaw)`: `Y * P * R`.
fn rotation(roll: f64, pitch: f64, yaw: f64) -> Mat4 {
    let (sr, cr) = roll.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let (sy, cy) = yaw.sin_cos();
    #[rustfmt::skip]
    let r = Mat4::from_rows([
        1.0, 0.0, 0.0, 0.0,
        0.0, cr, -sr, 0.0,
        0.0, sr, cr, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]);
    #[rustfmt::skip]
    let p = Mat4::from_rows([
        cp, 0.0, sp, 0.0,
        0.0, 1.0, 0.0, 0.0,
        -sp, 0.0, cp, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]);
    #[rustfmt::skip]
    let y = Mat4::from_rows([
        cy, -sy, 0.0, 0.0,
        sy, cy, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]);
    y * p * r
}

/// `doWithAlignmentLockTestTransforms`: translation with every combination
/// of -180° and 90° turns about each axis; single-axis turns of ±30° and
/// ±45°; for Valve 220 (`parallel`) turns about several axes at once and a
/// shear; and two scalings, one of them a mirror.
fn alignment_lock_test_transforms(parallel: bool) -> Vec<Mat4> {
    let radians = vm::to_radians64;
    let mut transforms = Vec::new();
    for i in 0..(1 << 7) {
        let mut xform = Mat4::IDENTITY;
        let bit = |b: u32| i & (1 << b) != 0;
        if bit(0) {
            xform = translation(DVec3::splat(100.0)) * xform;
        }
        let turns = [
            (1, rotation(radians(-180.0), 0.0, 0.0)),
            (2, rotation(0.0, radians(-180.0), 0.0)),
            (3, rotation(0.0, 0.0, radians(-180.0))),
            (4, rotation(radians(90.0), 0.0, 0.0)),
            (5, rotation(0.0, radians(90.0), 0.0)),
            (6, rotation(0.0, 0.0, radians(90.0))),
        ];
        for (b, turn) in turns {
            if bit(b) {
                xform = turn * xform;
            }
        }
        transforms.push(xform);
    }
    for degrees in [30.0, 45.0] {
        let r = radians(degrees);
        for turn in [
            rotation(r, 0.0, 0.0),
            rotation(-r, 0.0, 0.0),
            rotation(0.0, r, 0.0),
            rotation(0.0, -r, 0.0),
            rotation(0.0, 0.0, r),
            rotation(0.0, 0.0, -r),
        ] {
            transforms.push(turn);
        }
    }
    if parallel {
        for degrees in [30.0, 45.0] {
            let r = radians(degrees);
            for i in 0..(1 << 3) {
                let mut xform = Mat4::IDENTITY;
                if i & 1 != 0 {
                    xform = rotation(r, 0.0, 0.0) * xform;
                }
                if i & 2 != 0 {
                    xform = rotation(0.0, r, 0.0) * xform;
                }
                if i & 4 != 0 {
                    xform = rotation(0.0, 0.0, r) * xform;
                }
                transforms.push(xform);
            }
        }
        // `vm::shear_matrix(1, 0, 0, 0, 0, 0)`: x sheared toward y.
        #[rustfmt::skip]
        transforms.push(Mat4::from_rows([
            1.0, 0.0, 0.0, 0.0,
            1.0, 1.0, 0.0, 0.0,
            0.0, 0.0, 1.0, 0.0,
            0.0, 0.0, 0.0, 1.0,
        ]));
    }
    transforms.push(scaling(DVec3::new(2.0, 2.0, 1.0)));
    transforms.push(scaling(DVec3::new(2.0, 2.0, -1.0)));
    transforms
}

/// `checkAlignmentLockForFace`'s lock-on half for every face of a 128 cube
/// with a 64×64 texture.
fn assert_cube_keeps_uvs_under_lock(dialect: Dialect, parallel: bool) {
    let cube = cube(dialect);
    let polygons = polygons(&cube);
    let transforms = alignment_lock_test_transforms(parallel);
    let mut failures = Vec::new();
    for (line, (face, polygon)) in cube.iter().zip(&polygons).enumerate() {
        for (index, xform) in transforms.iter().enumerate() {
            if !lock_keeps_uvs(face, polygon, xform, [64, 64]) {
                failures.push((line, index));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "(face, transform) pairs whose UVs moved: {failures:?}"
    );
}

// TrenchBroom `testAlignmentLock_Paraxial`, lock-on transforms; Acceptance
// Texture lock 2 (port half) and 5.
#[test]
fn paraxial_lock_keeps_cube_uvs() {
    assert_cube_keeps_uvs_under_lock(Dialect::Standard, false);
}

// TrenchBroom `testAlignmentLock_Parallel`, lock-on transforms; Acceptance
// Texture lock 5.
#[test]
fn parallel_lock_keeps_cube_uvs() {
    assert_cube_keeps_uvs_under_lock(Dialect::Valve, true);
}

// TrenchBroom `testSetRotation_Paraxial`, run on every face of the cube
// where TrenchBroom checks the first.
#[test]
fn paraxial_rotation_turns_the_axes_about_the_texture_normal() {
    for face in cube(Dialect::Standard) {
        let normal = vm::Plane::from_points(&face.points)
            .expect("a face plane")
            .normal;
        let axes = Paraxial::new(normal, 0.0).axes;
        let texture_normal = vm::normalize(vm::cross(axes[0], axes[1]));
        let turn = Quat::new(texture_normal, vm::to_radians64(45.0));
        let turned = Paraxial::new(normal, -45.0).axes;
        for axis in 0..2 {
            assert!(
                turned[axis].abs_diff_eq(turn.rotate(axes[axis]), 1e-12),
                "{normal}: {turned:?}"
            );
        }
    }
}

/// The pyramid TrenchBroom's issue 2001 and 1995 tests read.
const PYRAMID: &str = "\
( 24 8 48 ) ( 32 16 -16 ) ( 24 -8 48 ) tlight11 [ 0 1 0 0 ] [ 0 0 -1 56 ] -0 1 1
( 8 -8 48 ) ( -0 -16 -16 ) ( 8 8 48 ) tlight11 [ 0 1 0 0 ] [ 0 0 -1 56 ] -0 1 1
( 8 8 48 ) ( -0 16 -16 ) ( 24 8 48 ) tlight11 [ 1 0 0 -0 ] [ 0 0 -1 56 ] -0 1 1
( 24 -8 48 ) ( 32 -16 -16 ) ( 8 -8 48 ) tlight11 [ 1 0 0 0 ] [ 0 0 -1 56 ] -0 1 1
( 8 -8 48 ) ( 8 8 48 ) ( 24 -8 48 ) tlight11 [ 1 0 0 0 ] [ 0 -1 0 48 ] -0 1 1
( -0 16 -16 ) ( -0 -16 -16 ) ( 32 16 -16 ) tlight11 [ -1 0 0 -0 ] [ 0 -1 0 48 ] -0 1 1
";

/// `vm::get_abs_max_component_axis`: the signed unit axis of the largest
/// component.
fn dominant_axis(v: DVec3) -> DVec3 {
    let axis = v.abs().max_position();
    let mut unit = DVec3::ZERO;
    unit[axis] = v[axis].signum();
    unit
}

// TrenchBroom `testValveRotation` (issue 2001): a 45° turn of a Valve face
// turns both axes about the texture normal.
#[test]
fn valve_rotate_uv_matches_trenchbroom() {
    let faces = brush_faces(PYRAMID);
    let west: Vec<&Face> = faces
        .iter()
        .filter(|face| {
            let normal = vm::Plane::from_points(&face.points)
                .expect("a face plane")
                .normal;
            dominant_axis(normal) == DVec3::NEG_X
        })
        .collect();
    assert_eq!(west.len(), 1);
    let face = west[0];
    let normal = vm::Plane::from_points(&face.points)
        .expect("a face plane")
        .normal;
    let axes = Alignment::read(&face.surface)
        .and_then(|alignment| alignment.axes)
        .expect("Valve axes");
    assert_eq!(axes, [DVec3::Y, DVec3::NEG_Z]);
    let texture_normal = vm::normalize(vm::cross(axes[0], axes[1]));
    assert!(vm::dot(texture_normal, normal) > 0.0);

    let turn = Quat::new(texture_normal, vm::to_radians64(45.0));
    let turned = parallel::set_rotation(axes, 0.0, 45.0);
    for axis in 0..2 {
        assert!(
            turned[axis].abs_diff_eq(turn.rotate(axes[axis]), 1e-6),
            "{turned:?}"
        );
    }
    // A difference of zero leaves the axes untouched.
    assert_eq!(parallel::set_rotation(axes, 45.0, 45.0), axes);
}

// TrenchBroom `move45DegreeFace` (issue 2315): moving a 45° Valve face
// along its normal with lock on succeeds with finite fields, and its texture
// stays put on it.
#[test]
fn moving_a_45_degree_valve_face_keeps_its_texture() {
    let faces = brush_faces(
        "\
( 64 64 16 ) ( 64 64 17 ) ( 64 65 16 ) __TB_empty [ 0 1 0 0 ] [ 0 0 -1 0 ] 0 1 1
( -64 -64 -16 ) ( -64 -64 -15 ) ( -63 -64 -16 ) __TB_empty [ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1
( 64 64 16 ) ( 64 65 16 ) ( 65 64 16 ) __TB_empty [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1
( -64 -64 -16 ) ( -63 -64 -16 ) ( -64 -63 -16 ) __TB_empty [ -1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1
( 32 -64 16 ) ( 48 -48 16 ) ( 48 -48 144 ) __TB_empty [ -0.707107 -0.707107 0 0 ] [ 0 0 -1 0 ] 0 1 1
",
    );
    let polygons = polygons(&faces);
    // TrenchBroom's test values, at the digits a double holds.
    let angled = DVec3::new(-0.707_106_781_186_547_5, 0.707_106_781_186_547_5, 0.0);
    let line = faces
        .iter()
        .position(|face| {
            Plane::from_points(&face.points)
                .is_some_and(|plane| plane.normal.abs_diff_eq(angled, 1e-9))
        })
        .expect("the angled face");
    let shift = translation(DVec3::new(
        -7.999_999_999_999_997,
        7.999_999_999_999_997,
        0.0,
    ));
    let surface = transform_by(&faces[line], centre(&polygons[line]), &shift, NOT_FOUND);
    assert!(
        surface.fields.iter().all(|field| match field {
            SurfaceField::Number(value) => value.is_finite(),
            SurfaceField::Word(_) => true,
        }),
        "{surface:?}"
    );
    assert!(lock_keeps_uvs(
        &faces[line],
        &polygons[line],
        &shift,
        NOT_FOUND
    ));
}

/// A Valve 220 box whose axes are turned 30° about each face's normal, at
/// uneven scales and offsets.
fn turned_valve_box() -> Vec<Face> {
    let (min, max) = (DVec3::new(-16.0, 8.0, 0.0), DVec3::new(48.0, 40.0, 96.0));
    let (x, y, z) = (DVec3::X, DVec3::Y, DVec3::Z);
    [
        [min, min + y, min + z],
        [max, max + z, max + y],
        [min, min + z, min + x],
        [max, max + x, max + z],
        [max, max + y, max + x],
        [min, min + x, min + y],
    ]
    .into_iter()
    .map(|points| {
        let mut surface = new_surface("metal/plate", Dialect::Valve, &points, &BUILT_IN);
        let axes = Alignment::read(&surface)
            .and_then(|alignment| alignment.axes)
            .expect("Valve axes");
        let [u, v] = parallel::set_rotation(axes, 0.0, 30.0);
        let number = SurfaceField::Number;
        for (at, value) in [
            (1, u.x),
            (2, u.y),
            (3, u.z),
            (4, 13.0),
            (7, v.x),
            (8, v.y),
            (9, v.z),
            (10, -7.5),
            (12, 30.0),
            (13, 0.5),
            (14, 2.0),
        ] {
            surface.fields[at] = number(value);
        }
        face(points, surface)
    })
    .collect()
}

/// The texture coordinate at `point` in texels, from the face line's
/// written numbers.
fn written_coordinate(face: &Face, point: DVec3) -> [f64; 2] {
    let value = |at: usize| match face.surface.fields[at] {
        SurfaceField::Number(value) => value,
        ref other => panic!("{other:?}"),
    };
    let axis = |at: usize| DVec3::new(value(at), value(at + 1), value(at + 2));
    [
        point.dot(axis(1)) / value(13) + value(4),
        point.dot(axis(7)) / value(14) + value(10),
    ]
}

// Acceptance Texture lock 1: under quarter and half turns and mirrors, each
// with a translation, every vertex of a Valve 220 brush keeps its texture
// coordinate modulo the texture size, read back from the written face lines.
#[test]
fn valve_lock_keeps_every_vertex_uv() {
    let size: Size = [64, 32];
    let quarter_z = DMat3::from_cols(DVec3::Y, DVec3::NEG_X, DVec3::Z);
    let quarter_x = DMat3::from_cols(DVec3::X, DVec3::Z, DVec3::NEG_Y);
    let motions = [
        quarter_z,
        quarter_x,
        quarter_z * quarter_z,
        DMat3::from_diagonal(DVec3::new(-1.0, 1.0, 1.0)),
        DMat3::from_diagonal(DVec3::new(1.0, -1.0, 1.0)),
        DMat3::from_diagonal(DVec3::new(1.0, 1.0, -1.0)),
    ]
    .map(|rotation| Motion {
        rotation,
        translation: DVec3::new(40.0, -24.5, 16.0),
    });
    for brush in [brush_faces(PYRAMID), turned_valve_box()] {
        let polygons = polygons(&brush);
        for motion in &motions {
            let matrix = super::matrix(motion);
            let moved: String = brush
                .iter()
                .zip(&polygons)
                .map(|(face, polygon)| {
                    let old = vm::Plane::from_points(&face.points).expect("a face plane");
                    let line = Face {
                        points: moved_points(&face.points, &old, &matrix),
                        surface: transform(face, centre(polygon), motion, size),
                        source: face.source.clone(),
                    };
                    face_line(&line, "\n")
                })
                .collect();
            let written = brush_faces(&moved);
            for ((before, after), polygon) in brush.iter().zip(&written).zip(&polygons) {
                for &vertex in polygon {
                    let was = written_coordinate(before, vertex);
                    let is = written_coordinate(after, matrix.point(vertex));
                    for axis in 0..2 {
                        let wrap = f64::from(size[axis]);
                        let difference = is[axis] - was[axis];
                        let error = difference - (difference / wrap).round() * wrap;
                        assert!(
                            error.abs() < 1e-3,
                            "{:?}: vertex {vertex} moved {error} texels on axis {axis}\n{moved}",
                            motion.rotation
                        );
                    }
                }
            }
        }
    }
}

// plan.md Corrections, research FS-1: both coordinate systems return before
// touching a field when either scale is 0, so only the points move.
#[test]
fn a_face_held_at_scale_zero_keeps_its_texture_fields() {
    let quarter = Motion {
        rotation: DMat3::from_cols(DVec3::Y, DVec3::NEG_X, DVec3::Z),
        translation: DVec3::new(8.0, 0.0, 0.0),
    };
    for line in [
        "( 0 0 0 ) ( 0 1 0 ) ( 1 0 0 ) wall [ 1 0 0 3 ] [ 0 -1 0 5 ] 0 0 1\n",
        "( 0 0 0 ) ( 0 1 0 ) ( 1 0 0 ) wall 3 5 0 1 0\n",
    ] {
        let face = &brush_faces(line)[0];
        assert_eq!(
            transform(face, DVec3::new(4.0, 4.0, 0.0), &quarter, [64, 64]),
            face.surface
        );
    }
}

// TrenchBroom `testCopyUVCoordSystem`: the -y face's texture copied onto
// the +x face of the same pyramid, by rotation about the edge the two
// planes share and by projection, gives TrenchBroom's axes. TrenchBroom
// compares with `vm::approx`; the port matches to 1e-12. The expected
// axes are TrenchBroom's literals, digits as written.
#[test]
#[allow(clippy::excessive_precision)]
fn copy_uv_coord_system_matches_trenchbroom() {
    let faces = brush_faces(PYRAMID);
    let polygons = polygons(&faces);
    let facing = |axis: DVec3| {
        let found: Vec<usize> = (0..faces.len())
            .filter(|&line| {
                let normal = vm::Plane::from_points(&faces[line].points)
                    .expect("a face plane")
                    .normal;
                dominant_axis(normal) == axis
            })
            .collect();
        assert_eq!(found.len(), 1, "one face leans most on {axis}");
        found[0]
    };
    let (neg_y, pos_x) = (facing(DVec3::NEG_Y), facing(DVec3::X));
    let source = Alignment::read(&faces[neg_y].surface).expect("a readable alignment");
    let snapshot = source.axes.expect("Valve axes");
    assert_eq!(snapshot, [DVec3::X, DVec3::NEG_Z]);
    let source_plane = vm::Plane::from_points(&faces[neg_y].points).expect("a face plane");
    let target = &faces[pos_x];
    let target_plane = vm::Plane::from_points(&target.points).expect("a face plane");

    let copy = |style: WrapStyle| {
        let mut attributes = Alignment::read(&target.surface)
            .expect("a readable alignment")
            .attributes;
        copy_uv_coord_system(
            snapshot,
            &source.attributes,
            &source_plane,
            &target_plane,
            centre(&polygons[pos_x]),
            &mut attributes,
            [1.0, 1.0],
            style,
        )
        .0
    };
    let close = |got: [DVec3; 2], want: [DVec3; 2]| {
        (0..2).all(|axis| got[axis].abs_diff_eq(want[axis], 1e-12))
    };

    let rotated = copy(WrapStyle::Rotation);
    let want = [
        DVec3::new(
            0.030303030303030123,
            0.96969696969696961,
            -0.24242424242424243,
        ),
        DVec3::new(
            -0.0037296037296037088,
            -0.24242424242424243,
            -0.97016317016317011,
        ),
    ];
    assert!(close(rotated, want), "{rotated:?}");

    let projected = copy(WrapStyle::Projection);
    assert!(
        close(projected, [DVec3::NEG_Y, DVec3::NEG_Z]),
        "{projected:?}"
    );
}
