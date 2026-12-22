//! Linked instances for the geometry verbs: an edit lands only in instances
//! that are exact translations of the selected one. The translation is
//! solved from the members' planes and point entities' origins and must
//! carry every member exactly. A turned or mirrored instance refuses: the
//! geometry carry moves each plane and point by an exact translation, and
//! this tool solves no exact planes and points under another motion.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::{DMat3, DVec3};
use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::Zero;

use super::linked::{Links, Place};
use crate::map::document::{Document, Entity, Face, Surface};
use crate::map::edit::translate::locked_surface;
use crate::map::edit::uv;
use crate::map::exact::{Plane, Point, Q, decimal, face_points};
use crate::map::query::diff::textures::TextureSizes;
use crate::map::view::containers::GROUP_CLASS;

/// The same child in another instance, and the exact translation from the
/// selected instance's frame into that one's.
#[derive(Debug, Clone)]
pub(super) struct Copy {
    pub(super) instance: usize,
    /// Document entity index.
    pub(super) entity: usize,
    pub(super) by: Point,
}

impl Links {
    /// The other instances' copies of the child at `place`, each with its
    /// exact translation. `Err` names the link when it does not prove, when
    /// an instance is turned or mirrored, or when no translation carries the
    /// members exactly.
    pub(super) fn exact_counterparts(
        &self,
        document: &Document,
        place: Place,
    ) -> Result<Vec<Copy>, String> {
        let copies = self.counterparts(document, place)?;
        let link = &self.links[place.link];
        let from = &link.instances[place.instance].members;
        copies
            .into_iter()
            .map(|copy| {
                if copy.motion.linear != DMat3::IDENTITY {
                    return Err(format!(
                        "an instance of `link:{}` is turned or mirrored against the selected one; \
                         the geometry verbs carry an edit only by translation, so make this edit \
                         in TrenchBroom",
                        link.id
                    ));
                }
                let to = &link.instances[copy.instance].members;
                let by = translation(document, from, to).ok_or_else(|| {
                    format!(
                        "no exact translation carries the selected instance of `link:{}` onto \
                         every other; its copies differ by more than a shift, so make this edit \
                         in TrenchBroom",
                        link.id
                    )
                })?;
                Ok(Copy {
                    instance: copy.instance,
                    entity: copy.entity,
                    by,
                })
            })
            .collect()
    }
}

/// The one translation `t` with every member of `from` plus `t` exactly its
/// counterpart in `to`: each brush plane onto the plane of its copy facing
/// the same way, each point entity's origin onto the copy's.
fn translation(document: &Document, from: &[usize], to: &[usize]) -> Option<Point> {
    // Each equation reads `direction · t = shift`.
    let mut equations: Vec<(Point, Q)> = Vec::new();
    for (&a, &b) in from.iter().zip(to) {
        let (original, copy) = (&document.entities[a], &document.entities[b]);
        if original.brushes.len() != copy.brushes.len() {
            return None;
        }
        for (ours, theirs) in original.brushes.iter().zip(&copy.brushes) {
            let (ours, theirs) = (planes(ours)?, planes(theirs)?);
            if ours.len() != theirs.len() {
                return None;
            }
            for (direction, at) in &ours {
                let (_, there) = theirs.iter().find(|(held, _)| held == direction)?;
                equations.push((direction.clone(), there - at));
            }
        }
        // The link proof reads no origin on a brush entity or a group, and
        // `move` leaves a brush entity's in place: only a point entity's
        // says where its copy went.
        if !original.brushes.is_empty() || original.classname() == GROUP_CLASS {
            continue;
        }
        match (origin(original), origin(copy)) {
            (Some(ours), Some(theirs)) => {
                let shift = theirs.sub(&ours);
                for axis in 0..3 {
                    let mut unit = [Q::zero(), Q::zero(), Q::zero()];
                    unit[axis] = Q::from_integer(1.into());
                    equations.push((Point(unit), shift.0[axis].clone()));
                }
            }
            (None, None) => {}
            _ => return None,
        }
    }
    let solved = solve(&equations)?;
    equations
        .iter()
        .all(|(direction, shift)| &direction.dot(&solved) == shift)
        .then_some(solved)
}

/// Each face's plane as its direction, the normal with the common factor of
/// its three components divided out, and its distance along that direction.
/// A `Plane` divides out the factor its distance shares too, so a plane and
/// its copy a fraction away can read different normals: `x = 0` is
/// `(-1,0,0,0)`, `x = 200.5` is `(-2,0,0,-401)`. By direction they pair,
/// and their distances compare on one scale.
fn planes(brush: &crate::map::document::Brush) -> Option<Vec<(Point, Q)>> {
    brush
        .faces
        .iter()
        .map(|face| {
            let plane = Plane::from_points(&face_points(face)?)?;
            let common = plane
                .normal
                .iter()
                .fold(BigInt::zero(), |gcd, value| gcd.gcd(value));
            let direction = plane
                .normal
                .clone()
                .map(|value| Q::new(value, common.clone()));
            Some((Point(direction), Q::new(plane.distance, common)))
        })
        .collect()
}

/// A point entity's `origin` as the decimals written.
fn origin(entity: &Entity) -> Option<Point> {
    let words: Vec<Q> = entity
        .property("origin")?
        .split_whitespace()
        .map(|word| decimal(word, true))
        .collect::<Option<_>>()?;
    Some(Point(words.try_into().ok()?))
}

/// `t` from the first three equations whose directions are independent.
fn solve(equations: &[(Point, Q)]) -> Option<Point> {
    for (i, a) in equations.iter().enumerate() {
        for (j, b) in equations.iter().enumerate().skip(i + 1) {
            let ab = a.0.cross(&b.0);
            if ab.is_zero() {
                continue;
            }
            for c in &equations[j + 1..] {
                let det = c.0.dot(&ab);
                if det.is_zero() {
                    continue;
                }
                // Cramer, as in the vertex solve.
                let bc = b.0.cross(&c.0);
                let ca = c.0.cross(&a.0);
                let point = Point(std::array::from_fn(|axis| {
                    (&a.1 * &bc.0[axis] + &b.1 * &ca.0[axis] + &c.1 * &ab.0[axis]) / &det
                }));
                return Some(point);
            }
        }
    }
    None
}

/// The selected instance's new face lines, carried into a linked copy: each
/// of the copy's new faces takes the selected face's surface moved by the
/// translation with texture lock, as `move` writes it, so the copy reads as
/// TrenchBroom's linked-group sync leaves it.
pub(super) struct Carried {
    faces: Vec<Face>,
    back: Point,
    delta: DVec3,
}

impl Carried {
    /// `faces`, one brush of the selected instance as written, carried by
    /// `by`.
    pub(super) fn new(faces: Vec<Face>, by: &Point) -> Self {
        Self {
            faces,
            back: by.negated(),
            delta: by.approx(),
        }
    }

    /// The surface of the copy's face on `plane`: the selected face on that
    /// plane moved back, with texture lock about its centre in the selected
    /// brush. `None` when the selected brush has no face there.
    pub(super) fn surface(&self, plane: &Plane, sizes: &TextureSizes) -> Option<Surface> {
        let back = plane.translated(&self.back);
        let line = self.faces.iter().position(|face| {
            face_points(face)
                .and_then(|points| Plane::from_points(&points))
                .is_some_and(|held| held == back)
        })?;
        let size = sizes.size(&self.faces[line].surface.texture);
        Some(locked_surface(&self.faces, line, self.delta, size))
    }

    /// The warning for each texture a carry wraps offsets by one texel for
    /// want of its size, not found or its PNG unreadable, as `move` warns,
    /// for each face of the selected brush that carries into the copy's face
    /// on its moved plane.
    pub(super) fn wrap_warnings(&self, sizes: &TextureSizes) -> Vec<String> {
        self.faces
            .iter()
            .filter(|face| uv::wraps(&face.surface))
            .filter_map(|face| {
                let texture = &face.surface.texture;
                sizes.lookup(texture).wrap_warning(texture)
            })
            .collect()
    }
}
