//! Linked-group instances: proof that they are rigid copies of each other,
//! brush for brush, before and after a merge.
//!
//! See: context/lib/build_pipeline.md §Map editing

use glam::{DMat3, DMat4, DVec3};

use crate::map::document::{Brush, Document};
use crate::map::geometry::{ON_PLANE_EPSILON, Plane};
use crate::map::selection::LinkSet;

/// Slack on a transformed unit normal, per component.
const NORMAL_EPSILON: f64 = 1e-6;

/// For one instance: per member entity, per brush, the face of this
/// instance that is each face of the first instance's brush, in that
/// brush's face order.
pub(crate) type FaceOrder = Vec<Vec<Vec<usize>>>;

/// The face correspondence of every instance of `set` with the first, or
/// `None` unless each instance is the first one under a rotation or mirror
/// plus a translation: entity for entity and brush for brush in file order,
/// every face on the moved plane of a face with the same texture.
///
/// Merging the same brushes at the same faces in every instance then keeps
/// the instances copies of each other, which is what TrenchBroom needs to
/// keep them linked. Faces may be listed in another order per instance:
/// TrenchBroom keeps the order, but a generator that writes instances may
/// not, and the editor compares brushes, not face order.
pub(crate) fn match_instances(document: &Document, set: &LinkSet) -> Option<Vec<FaceOrder>> {
    let first = set.instances.first()?;
    let reference = Instance::read(document, first)?;
    set.instances
        .iter()
        .map(|members| {
            let copy = Instance::read(document, members)?;
            if copy.layout() != reference.layout() {
                return None;
            }
            // The editor's recorded placement is only a hint, and the
            // face-order solve only a guess: either must then carry every
            // plane of the copy onto the reference.
            [
                recorded_motion(&reference, &copy),
                solved_motion(&reference, &copy),
            ]
            .into_iter()
            .flatten()
            .find_map(|motion| motion.face_order(&reference, &copy))
        })
        .collect()
}

struct Instance<'a> {
    /// The group's `_tb_transformation`, when it has a usable one.
    placement: Option<DMat4>,
    /// Per member entity, per brush.
    brushes: Vec<Vec<BrushFaces<'a>>>,
}

struct BrushFaces<'a> {
    planes: Vec<Plane>,
    textures: Vec<&'a str>,
}

impl<'a> Instance<'a> {
    fn read(document: &'a Document, members: &[usize]) -> Option<Self> {
        let root = &document.entities[*members.first()?];
        let placement = match root.property("_tb_transformation") {
            Some(text) => parse_placement(text),
            None => Some(DMat4::IDENTITY),
        };
        let brushes = members
            .iter()
            .map(|&member| {
                document.entities[member]
                    .brushes
                    .iter()
                    .map(BrushFaces::read)
                    .collect()
            })
            .collect::<Option<_>>()?;
        Some(Self { placement, brushes })
    }

    /// Face count per brush, per entity.
    fn layout(&self) -> Vec<Vec<usize>> {
        self.brushes
            .iter()
            .map(|entity| entity.iter().map(|brush| brush.planes.len()).collect())
            .collect()
    }

    fn planes(&self) -> impl Iterator<Item = &Plane> {
        self.brushes
            .iter()
            .flatten()
            .flat_map(|brush| &brush.planes)
    }
}

impl<'a> BrushFaces<'a> {
    fn read(brush: &'a Brush) -> Option<Self> {
        Some(Self {
            planes: brush
                .faces
                .iter()
                .map(|face| Plane::from_points(&face.points))
                .collect::<Option<_>>()?,
            textures: brush
                .faces
                .iter()
                .map(|face| face.surface.texture.as_str())
                .collect(),
        })
    }
}

/// Sixteen numbers, row by row, with the translation in the fourth column.
fn parse_placement(text: &str) -> Option<DMat4> {
    let values: Vec<f64> = text
        .split_whitespace()
        .map(|token| token.parse().ok())
        .collect::<Option<_>>()?;
    let rows: [f64; 16] = values.try_into().ok()?;
    Some(DMat4::from_cols_array(&rows).transpose())
}

/// A point of a copy moves to `rotation * point + translation` in the
/// reference.
struct Motion {
    rotation: DMat3,
    translation: DVec3,
}

impl Motion {
    /// `None` unless `rotation` is a rotation or mirror with no scale or
    /// shear.
    fn rigid(rotation: DMat3, translation: DVec3) -> Option<Self> {
        let drift = rotation.transpose() * rotation - DMat3::IDENTITY;
        let rigid = drift
            .to_cols_array()
            .iter()
            .all(|value| value.abs() <= NORMAL_EPSILON);
        (rigid && translation.is_finite()).then_some(Self {
            rotation,
            translation,
        })
    }

    /// Whether `plane` of the copy lands on `expected` of the reference.
    fn carries(&self, plane: &Plane, expected: &Plane) -> bool {
        let normal = self.rotation * plane.normal;
        // A plane's distance grows by `normal · translation`.
        let distance = plane.distance + expected.normal.dot(self.translation);
        (normal - expected.normal).abs().max_element() <= NORMAL_EPSILON
            && (distance - expected.distance).abs() <= ON_PLANE_EPSILON
    }

    /// The face correspondence under this motion, or `None` when some face
    /// of the reference has no face of the copy on it with its texture.
    fn face_order(&self, reference: &Instance, copy: &Instance) -> Option<FaceOrder> {
        let brush_order = |expected: &BrushFaces, brush: &BrushFaces| -> Option<Vec<usize>> {
            let mut taken = vec![false; brush.planes.len()];
            (0..expected.planes.len())
                .map(|face| {
                    let found = (0..brush.planes.len()).find(|&candidate| {
                        !taken[candidate]
                            && brush.textures[candidate] == expected.textures[face]
                            && self.carries(&brush.planes[candidate], &expected.planes[face])
                    })?;
                    taken[found] = true;
                    Some(found)
                })
                .collect()
        };
        reference
            .brushes
            .iter()
            .zip(&copy.brushes)
            .map(|(expected, entity)| {
                expected
                    .iter()
                    .zip(entity)
                    .map(|(expected, brush)| brush_order(expected, brush))
                    .collect()
            })
            .collect()
    }
}

/// The motion the two groups' `_tb_transformation` keys record.
fn recorded_motion(reference: &Instance, copy: &Instance) -> Option<Motion> {
    let between = reference.placement? * copy.placement?.inverse();
    let affine = between.row(3).abs_diff_eq(glam::DVec4::W, NORMAL_EPSILON);
    affine
        .then(|| Motion::rigid(DMat3::from_mat4(between), between.w_axis.truncate()))
        .flatten()
}

/// The motion solved from the planes themselves, taking the faces to be in
/// the same order in both instances.
fn solved_motion(reference: &Instance, copy: &Instance) -> Option<Motion> {
    let to_planes: Vec<&Plane> = reference.planes().collect();
    let from_planes: Vec<&Plane> = copy.planes().collect();
    let basis = independent_faces(&to_planes)?;
    let normals = |planes: &[&Plane]| {
        DMat3::from_cols(
            planes[basis[0]].normal,
            planes[basis[1]].normal,
            planes[basis[2]].normal,
        )
    };
    let (to, from) = (normals(&to_planes), normals(&from_planes));
    if from.determinant().abs() < 1e-3 {
        return None;
    }
    // Three planes fix the translation from how far each moved.
    let moved =
        DVec3::from_array(basis.map(|face| to_planes[face].distance - from_planes[face].distance));
    Motion::rigid(to * from.inverse(), to.transpose().inverse() * moved)
}

/// Three faces whose normals span space, as indices into `planes`.
fn independent_faces(planes: &[&Plane]) -> Option<[usize; 3]> {
    let first = planes.first()?.normal;
    let second = (1..planes.len()).find(|&face| first.cross(planes[face].normal).length() > 0.1)?;
    let across = first.cross(planes[second].normal);
    let third = (1..planes.len()).find(|&face| across.dot(planes[face].normal).abs() > 0.05)?;
    Some([0, second, third])
}
