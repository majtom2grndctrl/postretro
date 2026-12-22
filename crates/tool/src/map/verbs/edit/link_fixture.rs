//! A linked group in turned and mirrored instances, for the tests of the
//! verbs that carry an edit between them, and the check that every copy
//! holds the first instance's brushes carried: solid, names and texels.
//!
//! See: context/lib/testing_guide.md

use glam::{DMat3, DVec3};

use super::linked::Rigid;
use super::linked::carried_origin;
use super::linked_tests::proves;
use crate::map::document::{Document, Face, SurfaceField};
use crate::map::edit::ops::parse_vector;
use crate::map::edit::translate::{centres, face_order};
use crate::map::edit::uv;
use crate::map::geometry::{Hull, Plane};
use crate::map::merge::linked::Motion;
use crate::map::style::{face_line, origin_value};
use crate::map::test_maps::{entity, map, parse, worldspawn};
use crate::map::vm;

/// The side of every texture the fixture's maps are read with.
pub(super) const SIZE: u32 = 64;

/// Where an instance stands against the first.
#[derive(Debug, Clone, Copy)]
pub(super) struct Placed {
    linear: DMat3,
    shift: DVec3,
}

/// A quarter turn about z, then 512 along x.
pub(super) fn quarter() -> Placed {
    Placed {
        linear: DMat3::from_cols(DVec3::Y, DVec3::NEG_X, DVec3::Z),
        shift: DVec3::new(512.0, 0.0, 0.0),
    }
}

/// Mirrored across x, then 512 back along it.
pub(super) fn mirror() -> Placed {
    Placed {
        linear: DMat3::from_diagonal(DVec3::new(-1.0, 1.0, 1.0)),
        shift: DVec3::new(-512.0, 0.0, 0.0),
    }
}

/// `degrees` about z, then `shift`.
pub(super) fn turned(degrees: f64, shift: DVec3) -> Placed {
    Placed {
        linear: DMat3::from_rotation_z(degrees.to_radians()),
        shift,
    }
}

impl Placed {
    pub(super) fn point(&self, point: DVec3) -> DVec3 {
        self.linear * point + self.shift
    }

    fn motion(&self) -> Motion {
        Motion {
            rotation: self.linear,
            translation: self.shift,
        }
    }

    fn text(&self) -> String {
        let (r, t) = (self.linear.transpose(), self.shift);
        let row = |row: DVec3, shift: f64| format!("{} {} {} {shift}", row.x, row.y, row.z);
        format!(
            "{} {} {} 0 0 0 1",
            row(r.x_axis, t.x),
            row(r.y_axis, t.y),
            row(r.z_axis, t.z)
        )
    }

    /// `text`, one brush's face lines, carried here as TrenchBroom's linked
    /// sync writes it.
    fn brush(&self, text: &str) -> String {
        let document = parse(&map(&[worldspawn(&[text.to_string()])]));
        let faces = &document.entities[0].brushes[0].faces;
        let mut carried: Vec<Face> = faces
            .iter()
            .zip(centres(faces))
            .map(|(face, centre)| {
                let mut moved = face.clone();
                moved.points = face.points.map(|point| {
                    let point = self.point(point);
                    DVec3::from_array(point.to_array().map(|value| vm::correct(value, 0)))
                });
                if self.linear.determinant() < 0.0 {
                    moved.points.swap(1, 2);
                }
                moved.surface = uv::transform(face, centre, &self.motion(), [SIZE; 2]);
                moved.source.text = None;
                moved
            })
            .collect();
        carried.sort_by(face_order);
        carried.iter().map(|face| face_line(face, "\n")).collect()
    }
}

/// Link `room`: the first instance holds `brushes`, and a point entity for
/// each of `points`, a class and an origin; one more instance stands at each
/// of `placements`. Entities `1..` are the instances in order, each group
/// followed by its point entities; `after` follows.
pub(super) fn rooms(
    brushes: &[String],
    points: &[(&str, &str)],
    placements: &[Placed],
    after: &[String],
) -> String {
    let still = Placed {
        linear: DMat3::IDENTITY,
        shift: DVec3::ZERO,
    };
    let mut entities = vec![worldspawn(&[])];
    for (instance, placed) in std::iter::once(&still).chain(placements).enumerate() {
        let id = (instance + 1).to_string();
        let placement = placed.text();
        let mut keys = vec![
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_name", "room"),
            ("_tb_id", id.as_str()),
            ("_tb_linked_group_id", "room"),
        ];
        let carried: Vec<String> = if instance == 0 {
            brushes.to_vec()
        } else {
            keys.push(("_tb_transformation", placement.as_str()));
            brushes.iter().map(|brush| placed.brush(brush)).collect()
        };
        entities.push(entity(entities.len(), &keys, &carried));
        for &(class, origin) in points {
            let motion = Rigid {
                linear: placed.linear,
                translation: placed.shift,
            };
            let origin = parse_vector(origin).expect("an origin");
            let origin = carried_origin(&motion, class, origin).expect("a known class");
            entities.push(entity(
                entities.len(),
                &[
                    ("classname", class),
                    ("origin", &origin_value(origin)),
                    ("_tb_group", &id),
                ],
                &[],
            ));
        }
    }
    entities.extend_from_slice(after);
    map(&entities)
}

/// Every face of a brush with its polygon.
fn polygons(document: &Document, entity: usize, brush: usize) -> Vec<(Face, Vec<DVec3>)> {
    let faces = &document.entities[entity].brushes[brush].faces;
    let planes: Vec<Option<Plane>> = faces
        .iter()
        .map(|face| Plane::from_points(&face.points))
        .collect();
    Hull::of(&planes)
        .expect("a closed brush")
        .faces
        .iter()
        .map(|held| (faces[held.line].clone(), held.polygon.clone()))
        .collect()
}

fn number(face: &Face, at: usize) -> f64 {
    match &face.surface.fields[at] {
        SurfaceField::Number(value) => *value,
        other => panic!("field {at} is {other:?}"),
    }
}

/// A Valve 220 face's texture coordinate at `point`, offsets included, as
/// TrenchBroom computes it: along each axis over its scale, plus its offset.
pub(super) fn texture_coordinate(face: &Face, point: DVec3) -> [f64; 2] {
    let axis = |at: usize| DVec3::new(number(face, at), number(face, at + 1), number(face, at + 2));
    [
        point.dot(axis(1)) / number(face, 13) + number(face, 4),
        point.dot(axis(7)) / number(face, 14) + number(face, 10),
    ]
}

/// The brushes of document entity `copy` are those of `source` carried to
/// `placed`: as many, and each source face has a copy on the carried
/// vertices with its texture name and, at every vertex, its texture
/// coordinate modulo [`SIZE`], within the precision a face line is written
/// at.
pub(super) fn assert_carried(text: &str, source: usize, copy: usize, placed: Placed) {
    let document = parse(text);
    let count = document.entities[source].brushes.len();
    assert_eq!(document.entities[copy].brushes.len(), count, "{text}");
    for brush in 0..count {
        let copies = polygons(&document, copy, brush);
        let faces = polygons(&document, source, brush);
        assert_eq!(faces.len(), copies.len(), "brush {brush} of entity {copy}");
        for (face, polygon) in faces {
            let carried: Vec<DVec3> = polygon.iter().map(|&vertex| placed.point(vertex)).collect();
            let (held, _) = copies
                .iter()
                .find(|(_, corners)| {
                    corners.len() == carried.len()
                        && carried.iter().all(|point| {
                            corners.iter().any(|corner| corner.distance(*point) < 2e-3)
                        })
                })
                .unwrap_or_else(|| panic!("entity {copy} has no face on {carried:?}: {copies:?}"));
            assert_eq!(held.surface.texture, face.surface.texture);
            for (&vertex, &moved) in polygon.iter().zip(&carried) {
                let want = texture_coordinate(&face, vertex);
                let got = texture_coordinate(held, moved);
                for axis in 0..2 {
                    let gap = got[axis] - want[axis];
                    let off = gap - f64::from(SIZE) * (gap / f64::from(SIZE)).round();
                    assert!(
                        off.abs() < 5e-3,
                        "axis {axis} at {vertex}: {got:?} against {want:?} in entity {copy}"
                    );
                }
            }
        }
    }
}

/// [`assert_carried`] for each of `placements`, the instances of a
/// [`rooms`] map with `points` point entities each, which still prove
/// copies.
pub(super) fn assert_instances(text: &str, points: usize, placements: &[Placed]) {
    for (instance, &placed) in placements.iter().enumerate() {
        assert_carried(text, 1, 1 + (instance + 1) * (points + 1), placed);
    }
    assert!(proves(text), "{text}");
}
