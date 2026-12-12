//! Linked instances for the geometry verbs: an edit lands only in instances
//! that are exact translations of the selected one. The translation is
//! solved from the members' planes and written origins and must carry every
//! member exactly; a turned or mirrored instance refuses until `rotate`
//! brings TrenchBroom's texture lock for rotations.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::DMat3;
use num_traits::Zero;

use super::linked::{Links, Place};
use crate::map::document::{Document, Entity};
use crate::map::exact::{Plane, Point, Q, decimal, face_points};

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
/// counterpart in `to`: each brush plane onto the plane of its copy with
/// the same normal, each written origin onto the copy's.
fn translation(document: &Document, from: &[usize], to: &[usize]) -> Option<Point> {
    // Each equation reads `normal · t = shift`.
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
            for plane in &ours {
                let partner = theirs.iter().find(|held| held.normal == plane.normal)?;
                let shift = Q::from_integer(&partner.distance - &plane.distance);
                equations.push((plane.normal_point(), shift));
            }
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
        .all(|(normal, shift)| &normal.dot(&solved) == shift)
        .then_some(solved)
}

fn planes(brush: &crate::map::document::Brush) -> Option<Vec<Plane>> {
    brush
        .faces
        .iter()
        .map(|face| Plane::from_points(&face_points(face)?))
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

/// `t` from the first three equations whose normals are independent.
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
