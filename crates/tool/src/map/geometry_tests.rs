//! Planes from face points and the solids they bound.
//!
//! See: context/lib/testing_guide.md

use glam::DVec3;

use super::geometry::{Plane, Solid, area, perimeter};
use super::test_maps::{parse, plain, planes_brush, worldspawn};

fn planes_of(faces: String) -> Vec<Plane> {
    let document = parse(&worldspawn(&[faces]));
    document.entities[0].brushes[0]
        .faces
        .iter()
        .map(|face| Plane::from_points(&face.points).expect("three points span a plane"))
        .collect()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * b.abs().max(1.0)
}

#[test]
fn a_face_normal_points_out_of_the_brush() {
    let planes = planes_of(plain([0.0, 0.0, 0.0], [64.0, 32.0, 16.0]));
    let normals: Vec<DVec3> = planes.iter().map(|plane| plane.normal).collect();
    assert_eq!(
        normals,
        [
            DVec3::NEG_X,
            DVec3::NEG_Y,
            DVec3::NEG_Z,
            DVec3::Z,
            DVec3::Y,
            DVec3::X
        ]
    );
    assert_eq!(planes[5].distance, 64.0);
    // Inside is negative, outside positive.
    assert!(planes[5].offset(DVec3::new(32.0, 8.0, 8.0)) < 0.0);
    assert!(planes[5].offset(DVec3::new(96.0, 8.0, 8.0)) > 0.0);
}

#[test]
fn collinear_points_make_no_plane() {
    let points = [DVec3::ZERO, DVec3::X, DVec3::X * 2.0];
    assert_eq!(Plane::from_points(&points), None);
}

#[test]
fn a_box_is_a_solid_with_its_volume_and_face_areas() {
    let solid = Solid::from_planes(planes_of(plain([0.0, 0.0, 0.0], [64.0, 32.0, 16.0])))
        .expect("a box is a solid");
    assert!(close(solid.volume, 64.0 * 32.0 * 16.0));
    assert!(close(
        solid.surface_area(),
        2.0 * (64.0 * 32.0 + 64.0 * 16.0 + 32.0 * 16.0)
    ));
    assert!(close(area(&solid.faces[0]), 32.0 * 16.0));
    assert!(close(perimeter(&solid.faces[0]), 2.0 * (32.0 + 16.0)));
    assert_eq!(solid.faces[0].len(), 4);
    assert_eq!(solid.vertices().count(), 24);
}

#[test]
fn volume_holds_far_from_the_origin() {
    let solid = Solid::from_planes(planes_of(plain(
        [60_000.0, -60_016.0, 30_000.0],
        [60_008.0, -60_000.0, 30_004.0],
    )))
    .expect("a small box far away is still a solid");
    assert!(close(solid.volume, 8.0 * 16.0 * 4.0), "{}", solid.volume);
}

#[test]
fn a_slanted_prism_is_a_solid() {
    // A ramp: right triangle 64 long and 32 high, 16 wide.
    let ramp = planes_brush(
        &[
            ([0.0, 0.0, -1.0], [0.0, 0.0, 0.0]),
            ([-1.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
            ([0.0, -1.0, 0.0], [0.0, 0.0, 0.0]),
            ([0.0, 1.0, 0.0], [0.0, 16.0, 0.0]),
            ([1.0, 0.0, 2.0], [64.0, 0.0, 0.0]),
        ],
        "wall",
    );
    let solid = Solid::from_planes(planes_of(ramp)).expect("a ramp is a solid");
    assert!(
        close(solid.volume, 64.0 * 32.0 / 2.0 * 16.0),
        "{}",
        solid.volume
    );
    assert_eq!(solid.faces[2].len(), 3, "the side faces are triangles");
}

#[test]
fn planes_that_do_not_bound_a_solid_are_refused() {
    let cube = planes_of(plain([0.0; 3], [64.0; 3]));

    let mut open = cube.clone();
    open.pop();
    assert!(
        Solid::from_planes(open).is_none(),
        "five faces leave it open"
    );

    let mut repeated = cube.clone();
    repeated.push(cube[0]);
    assert!(Solid::from_planes(repeated).is_none(), "a plane twice");

    let mut redundant = cube.clone();
    redundant.push(Plane {
        normal: DVec3::X,
        distance: 128.0,
    });
    assert!(
        Solid::from_planes(redundant).is_none(),
        "a plane with no face"
    );

    let mut touching = cube.clone();
    touching.push(Plane {
        normal: DVec3::new(1.0, 1.0, 0.0).normalize(),
        distance: DVec3::new(64.0, 64.0, 0.0).dot(DVec3::new(1.0, 1.0, 0.0).normalize()),
    });
    assert!(
        Solid::from_planes(touching).is_none(),
        "a plane that only touches an edge has no face"
    );

    let mut empty = cube.clone();
    empty[5].distance = -8.0;
    assert!(Solid::from_planes(empty).is_none(), "an inside-out brush");

    assert!(Solid::from_planes(cube[..3].to_vec()).is_none());
}
