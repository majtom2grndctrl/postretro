//! Linked instances for the geometry verbs: an edit lands only in instances
//! an exact motion carries the selected one onto. Its linear part permutes
//! and signs the axes, as quarter turns and mirrors do; its shift is solved
//! from the members' planes and point entities' origins. Together they must
//! carry every member exactly, or the edit refuses.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::DVec3;
use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::Zero;

use super::linked::{Counterpart, Links, Place};
use crate::map::blocked::Blocked;
use crate::map::document::{Document, Entity, Face, Surface};
use crate::map::edit::transform::centres;
use crate::map::edit::uv;
use crate::map::exact::{ExactMotion, Plane, Point, Q, decimal, face_points};
use crate::map::fgd::{ClassUse, Definitions};
use crate::map::query::diff::textures::TextureSizes;
use crate::map::view::containers::GROUP_CLASS;

/// The same child in another instance, and the exact motion from the
/// selected instance's frame into that one's.
#[derive(Debug, Clone)]
pub(super) struct Copy {
    pub(super) instance: usize,
    /// Document entity index.
    pub(super) entity: usize,
    pub(super) motion: ExactMotion,
}

impl Links {
    /// The other instances' copies of the child at `place`, each with its
    /// exact motion. `Err` names the link when it does not prove, when an
    /// instance is turned off the axes, or when no shift carries the turned
    /// members exactly.
    pub(super) fn exact_counterparts(
        &self,
        document: &Document,
        place: Place,
    ) -> Result<Vec<Copy>, String> {
        let copies = self.counterparts(document, place)?;
        let link = &self.links[place.link];
        let from = &link.instances[place.instance].members;
        let turned: Vec<(Counterpart, Option<ExactMotion>)> = copies
            .into_iter()
            .map(|copy| (copy, ExactMotion::turning(&copy.motion.rotation)))
            .collect();
        let apart = |bad: Vec<usize>| self.to_part(place.link, place.instance, &bad);
        let off: Vec<usize> = turned
            .iter()
            .filter(|(_, turning)| turning.is_none())
            .map(|(copy, _)| copy.instance)
            .collect();
        if !off.is_empty() {
            let blocked = Blocked::OffAxes {
                link: link.id.clone(),
                turned: apart(off),
            };
            return Err(blocked.to_string());
        }
        let mut loose = Vec::new();
        let mut exact = Vec::new();
        for (copy, turning) in turned {
            let to = &link.instances[copy.instance].members;
            match turning.and_then(|turning| solved(document, from, to, turning, &self.definitions))
            {
                Some(motion) => exact.push(Copy {
                    instance: copy.instance,
                    entity: copy.entity,
                    motion,
                }),
                None => loose.push(copy.instance),
            }
        }
        if !loose.is_empty() {
            let blocked = Blocked::InexactLink {
                link: link.id.clone(),
                loose: apart(loose),
            };
            return Err(blocked.to_string());
        }
        Ok(exact)
    }
}

/// `turning` with the one shift `t` that puts every member of `from`,
/// turned, exactly on its counterpart in `to`: each brush plane onto the
/// plane of its copy facing the turned way, each point entity's origin onto
/// the copy's.
fn solved(
    document: &Document,
    from: &[usize],
    to: &[usize],
    turning: ExactMotion,
    definitions: &Definitions,
) -> Option<ExactMotion> {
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
                let direction = turning.vector(direction);
                let (_, there) = theirs.iter().find(|(held, _)| held == &direction)?;
                let shift = there - at;
                equations.push((direction, shift));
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
                // The definition box turns about its centre, so the origin
                // lands where the turned box's own origin does.
                let centre = if turning.is_translation() {
                    Point([Q::zero(), Q::zero(), Q::zero()])
                } else {
                    box_centre(&definitions.of_entity(original))?
                };
                let shift = theirs.add(&centre).sub(&turning.vector(&ours.add(&centre)));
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
        .then(|| turning.shifted_by(solved))
}

/// The centre of the definition box of `class`, from its origin. `None` for a
/// class no FGD declares.
fn box_centre(class: &ClassUse<'_>) -> Option<Point> {
    let (min, max) = class.found?.size.unwrap_or_default();
    let two = Q::from_integer(2.into());
    let mut centre = [Q::zero(), Q::zero(), Q::zero()];
    for axis in 0..3 {
        centre[axis] = (Q::from_float(min[axis])? + Q::from_float(max[axis])?) / &two;
    }
    Some(Point(centre))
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
pub(super) fn origin(entity: &Entity) -> Option<Point> {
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
/// of the copy's new or pushed faces takes the selected face's surface under
/// the motion with texture lock, so the copy reads as TrenchBroom's
/// linked-group sync leaves it.
pub(super) struct Carried {
    faces: Vec<Face>,
    motion: ExactMotion,
}

impl Carried {
    /// `faces`, one brush of the selected instance as written, carried by
    /// `motion`.
    pub(super) fn new(faces: Vec<Face>, motion: &ExactMotion) -> Self {
        Self {
            faces,
            motion: motion.clone(),
        }
    }

    /// The surface of the copy's face on `plane`, its line stating it by
    /// `points`: the selected face on that plane carried back, with texture
    /// lock about its centre in the selected brush. `None` when the selected
    /// brush has no face there.
    pub(super) fn surface(
        &self,
        plane: &Plane,
        points: &[DVec3; 3],
        sizes: &TextureSizes,
    ) -> Option<Surface> {
        let back = plane.moved(&self.motion.inverse());
        let line = self.faces.iter().position(|face| {
            face_points(face)
                .and_then(|points| Plane::from_points(&points))
                .is_some_and(|held| held == back)
        })?;
        let face = &self.faces[line];
        let size = sizes.size(&face.surface.texture);
        let centre = centres(&self.faces)[line];
        let motion = self.motion.approx();
        Some(uv::transform_onto(face, centre, &motion, points, size))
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
