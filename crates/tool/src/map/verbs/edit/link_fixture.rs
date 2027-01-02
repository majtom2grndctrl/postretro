//! A linked group in turned and mirrored instances, for the tests of the
//! verbs that carry an edit between them, and the check that every copy
//! holds the first instance's brushes carried: solid, names and texels.
//!
//! See: context/lib/testing_guide.md

use glam::{DMat3, DVec3};

use super::linked_tests::proves;
use crate::map::document::{Document, Face, SurfaceField};
use crate::map::edit::facing::carried_origin;
use crate::map::edit::ops::parse_vector;
use crate::map::edit::transform::{centres, face_order};
use crate::map::edit::uv;
use crate::map::exact::{ExactMotion, Point, Q, Solid};
use crate::map::fgd::{ClassKind, Definitions};
use crate::map::geometry::{Hull, Plane};
use crate::map::merge_brushes::linked::Motion;
use crate::map::style::{face_line, origin_value};
use crate::map::test_maps::{cuboid, entity, map, parse, worldspawn};
use crate::map::vm;

/// The side of every texture the fixture's maps are read with.
pub(super) const SIZE: u32 = 64;

/// Where an instance stands against the first.
#[derive(Debug, Clone, Copy)]
pub(in crate::map::verbs) struct Placed {
    linear: DMat3,
    shift: DVec3,
}

/// Where the first instance stands.
pub(in crate::map::verbs) fn still() -> Placed {
    Placed {
        linear: DMat3::IDENTITY,
        shift: DVec3::ZERO,
    }
}

/// A quarter turn about z, then 512 along x.
pub(in crate::map::verbs) fn quarter() -> Placed {
    Placed {
        linear: DMat3::from_cols(DVec3::Y, DVec3::NEG_X, DVec3::Z),
        shift: DVec3::new(512.0, 0.0, 0.0),
    }
}

/// Mirrored across x, then 512 back along it.
pub(in crate::map::verbs) fn mirror() -> Placed {
    Placed {
        linear: DMat3::from_diagonal(DVec3::new(-1.0, 1.0, 1.0)),
        shift: DVec3::new(-512.0, 0.0, 0.0),
    }
}

/// `degrees` about z, then `shift`.
pub(in crate::map::verbs) fn turned(degrees: f64, shift: DVec3) -> Placed {
    Placed {
        linear: DMat3::from_rotation_z(degrees.to_radians()),
        shift,
    }
}

/// `linear` about `pivot`.
pub(in crate::map::verbs) fn about(linear: DMat3, pivot: DVec3) -> Placed {
    Placed {
        linear,
        shift: pivot - linear * pivot,
    }
}

/// A quarter turn about the vertical through `pivot`, +x to +y.
pub(super) fn quarter_about(pivot: DVec3) -> Placed {
    about(quarter().linear, pivot)
}

/// A mirror across the plane normal to `axis` through `coordinate` on it.
pub(super) fn mirror_across(axis: usize, coordinate: f64) -> Placed {
    let mut flip = DVec3::ONE;
    flip[axis] = -1.0;
    let mut on_plane = DVec3::ZERO;
    on_plane[axis] = coordinate;
    about(DMat3::from_diagonal(flip), on_plane)
}

impl Placed {
    /// `self` after `first`.
    pub(super) fn after(&self, first: &Self) -> Self {
        Self {
            linear: self.linear * first.linear,
            shift: self.point(first.shift),
        }
    }

    pub(super) fn point(&self, point: DVec3) -> DVec3 {
        self.linear * point + self.shift
    }

    pub(super) fn motion(&self) -> Motion {
        Motion {
            rotation: self.linear,
            translation: self.shift,
        }
    }

    /// Where a point entity of engine class `class` at `origin` lands.
    pub(super) fn point_entity(&self, class: &str, origin: DVec3) -> DVec3 {
        let engine = Definitions::of(None);
        let class = engine.class(class, ClassKind::Point);
        carried_origin(&self.motion(), &class, origin).expect("an engine class")
    }

    /// The same motion on exact geometry. Panics off the quarter turns and
    /// mirrors.
    pub(super) fn exact(&self) -> ExactMotion {
        let shift = self
            .shift
            .to_array()
            .map(|value| Q::from_float(value).expect("a finite shift"));
        ExactMotion::turning(&self.linear)
            .expect("a quarter turn or a mirror")
            .shifted_by(Point(shift))
    }

    /// The box `low..high` carried here, as a verb takes one.
    pub(super) fn corners(&self, low: [f64; 3], high: [f64; 3]) -> String {
        let (a, b) = (
            self.point(DVec3::from_array(low)),
            self.point(DVec3::from_array(high)),
        );
        format!("{}..{}", typed(a.min(b)), typed(a.max(b)))
    }

    /// Three points stating a plane, carried here as `clip` takes them, still
    /// wound for the side they faced.
    pub(super) fn plane(&self, points: [[f64; 3]; 3]) -> [String; 3] {
        let mut carried = points.map(|point| typed(self.point(DVec3::from_array(point))));
        if self.linear.determinant() < 0.0 {
            carried.swap(1, 2);
        }
        carried
    }

    /// As `_tb_transformation` states it.
    pub(super) fn text(&self) -> String {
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
    pub(super) fn brush(&self, text: &str) -> String {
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

/// `point` as a verb takes one.
fn typed(point: DVec3) -> String {
    let [x, y, z] = point.to_array().map(|value| value + 0.0);
    format!("{x},{y},{z}")
}

/// A box off the origin, its three sizes unlike and its opposite faces'
/// textures too: no turn or mirror carries it onto itself.
pub(super) const BLOCK: ([f64; 3], [f64; 3]) = ([16.0, -24.0, 8.0], [80.0, 32.0, 56.0]);

pub(super) fn block() -> String {
    cuboid(
        BLOCK.0,
        BLOCK.1,
        ["kit/a", "kit/b", "kit/c", "kit/a", "kit/c", "kit/b"],
    )
    .replace("[ 0 0 -1 0 ] 0 1 1", "[ 0 0 -1 5 ] 0 0.5 2")
    .replace("[ 0 -1 0 0 ] 0 1 1", "[ 0 -1 0 9 ] 0 1 0.25")
}

/// A wedge beside [`block`] whose top falls 1 in 2 toward +x.
pub(super) const WEDGE: ([f64; 3], [f64; 3]) = ([128.0, -16.0, 8.0], [224.0, 48.0, 56.0]);

pub(super) fn wedge() -> String {
    let sides: String = cuboid(WEDGE.0, WEDGE.1, ["kit/b"; 6])
        .lines()
        .enumerate()
        // The box's +z and +x faces give way to the slope.
        .filter(|(line, _)| ![3, 5].contains(line))
        .map(|(_, line)| format!("{line}\n"))
        .collect();
    format!(
        "{sides}( 224 -16 8 ) ( 128 -16 56 ) ( 224 48 8 ) kit/a [ 0 1 0 3 ] \
         [ 0.8944271909999159 0 -0.4472135954999579 7 ] 0 1 0.5\n"
    )
}

/// A roof across one side of [`block`], its ridge along y: two oblique
/// planes, which every turn or mirror of it lists in another order.
pub(super) const ROOF: ([f64; 3], [f64; 3]) = ([0.0, -40.0, 20.0], [96.0, 8.0, 44.0]);

pub(super) fn roof() -> String {
    let sides: String = cuboid(ROOF.0, ROOF.1, ["kit/c"; 6])
        .lines()
        .enumerate()
        // The box's -x, +z and +x faces give way to the slopes.
        .filter(|(line, _)| ![0, 3, 5].contains(line))
        .map(|(_, line)| format!("{line}\n"))
        .collect();
    format!(
        "{sides}( 0 -40 20 ) ( 0 8 20 ) ( 48 -40 44 ) kit/d [ 0 1 0 3 ] \
         [ 0.8944271909999159 0 0.4472135954999579 7 ] 0 1 0.5\n\
         ( 96 -40 20 ) ( 48 -40 44 ) ( 96 8 20 ) kit/e [ 0 1 0 6 ] \
         [ 0.8944271909999159 0 -0.4472135954999579 2 ] 0 0.5 1\n"
    )
}

/// Every texture of [`block`], [`wedge`] and [`roof`].
pub(super) const TEXTURES: [&str; 5] = ["kit/a", "kit/b", "kit/c", "kit/d", "kit/e"];

/// Link `room`: the first instance holds `brushes`, and a point entity for
/// each of `points`, a class and an origin; one more instance stands at each
/// of `placements`. Entities `1..` are the instances in order, each group
/// followed by its point entities; `after` follows.
pub(in crate::map::verbs) fn rooms(
    brushes: &[String],
    points: &[(&str, &str)],
    placements: &[Placed],
    after: &[String],
) -> String {
    let mut entities = vec![worldspawn(&[])];
    for (instance, placed) in std::iter::once(&still()).chain(placements).enumerate() {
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
            let origin = parse_vector(origin).expect("an origin");
            let origin = placed.point_entity(class, origin);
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

/// A face's texture coordinate at `point`, offsets included, as TrenchBroom
/// computes it: along each axis over its scale, plus its offset.
pub(super) fn texture_coordinate(face: &Face, point: DVec3) -> [f64; 2] {
    if !face.surface.states_axes() {
        let axes = uv::texture_axes(face).expect("a face with a plane");
        return [0, 1].map(|at| point.dot(axes[at]) / number(face, 3 + at) + number(face, at));
    }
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
    assert_moved((text, source), (text, copy), placed);
}

/// [`assert_carried`] between two maps, each with a document entity: the
/// brushes a run read and the brushes it wrote.
pub(super) fn assert_moved(read: (&str, usize), wrote: (&str, usize), placed: Placed) {
    let ((read, source), (text, copy)) = (read, wrote);
    let (read, document) = (parse(read), parse(text));
    let count = read.entities[source].brushes.len();
    assert_eq!(document.entities[copy].brushes.len(), count, "{text}");
    for brush in 0..count {
        let copies = polygons(&document, copy, brush);
        let faces = polygons(&read, source, brush);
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

/// [`assert_instances`], and each copy's brushes are the first instance's
/// carried exactly, brush for brush.
pub(super) fn assert_exact_instances(text: &str, points: usize, placements: &[Placed]) {
    assert_instances(text, points, placements);
    let document = parse(text);
    let solids = |instance: usize| -> Vec<Solid> {
        document.entities[1 + instance * (points + 1)]
            .brushes
            .iter()
            .map(|brush| Solid::of_brush(brush).expect("a closed solid"))
            .collect()
    };
    for (instance, placed) in placements.iter().enumerate() {
        for (brush, (ours, copy)) in solids(0).iter().zip(solids(instance + 1)).enumerate() {
            let carried = ours.moved(&placed.exact());
            assert!(
                copy.same_as(&carried),
                "brush {brush}: {copy:?} is not {carried:?}"
            );
        }
    }
}
