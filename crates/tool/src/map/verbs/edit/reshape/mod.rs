//! What the reshape verbs share: a selected brush read exactly, its copies
//! in the other instances of a link, the grid test on the vertices a run
//! makes, and the write with its lock test.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

pub(super) mod cut;
#[cfg(test)]
mod cut_tests;
mod cutter;
mod exposed;
pub(super) mod push;
#[cfg(test)]
mod push_tests;

use crate::map::document::{Brush, Face, NodeId, Surface};
use crate::map::edit::lock::shape_of_faces;
use crate::map::exact::{ExactMotion, Plane, Point, Q, Solid, faces_with, on_grid};
use crate::map::view::ObjectId;

use super::Session;
use super::brush::plane_text;
use super::exact_args::point_text;

/// A brush of the map as read: where it stands and how the run names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Held {
    /// Document entity index, as read.
    pub(super) entity: usize,
    /// The brush's index in that entity, as read.
    pub(super) held: usize,
    pub(super) id: NodeId,
    pub(super) object: ObjectId,
}

impl Held {
    pub(super) fn of(session: &Session<'_>, entity: usize, held: usize) -> Self {
        Self {
            entity,
            held,
            id: session.run.before.entities[entity].brushes[held].id,
            object: session.brush_object(entity, held),
        }
    }

    /// View brush `brush`.
    pub(super) fn of_view(session: &Session<'_>, brush: usize) -> Self {
        let (entity, held) = session.index.view.brushes[brush].source;
        Self::of(session, entity, held)
    }

    pub(super) fn brush<'a>(&self, session: &Session<'a>) -> &'a Brush {
        &session.run.before.entities[self.entity].brushes[self.held]
    }
}

/// `held` read exactly, or `None` with a problem naming it.
pub(super) fn sound(session: &mut Session<'_>, held: Held) -> Option<Solid> {
    match Solid::of_brush(held.brush(session)) {
        Ok(solid) => Some(solid),
        Err(reason) => {
            let problem = format!(
                "{} is not a closed convex solid read exactly ({reason}); reshape verbs take \
                 sound brushes only",
                session.describe(held.object)
            );
            session.problems.push(problem);
            None
        }
    }
}

/// `held`'s copy in every other instance of a link it sits inside, each with
/// the exact motion from `held`'s instance into that one's. `Err` names the
/// link.
pub(super) fn copies(
    session: &Session<'_>,
    held: Held,
) -> Result<Vec<(Held, ExactMotion)>, String> {
    let Some(place) = session.links.place(held.entity) else {
        return Ok(Vec::new());
    };
    let document = session.index.view.document;
    let found = session.links.exact_counterparts(document, place)?;
    Ok(found
        .into_iter()
        .map(|copy| (Held::of(session, copy.entity, held.held), copy.motion))
        .collect())
}

/// [`copies`] for a cut, which carries only by a shift.
pub(super) fn shifted_copies(
    session: &Session<'_>,
    held: Held,
) -> Result<Vec<(Held, Point)>, String> {
    if let Some(place) = session.links.place(held.entity) {
        let document = session.index.view.document;
        session.links.exact_translations(document, place)?;
    }
    let found = copies(session, held)?;
    Ok(found
        .into_iter()
        .map(|(copy, motion)| (copy, motion.shift))
        .collect())
}

/// Push `problem` unless the run already holds it: a link that cannot be
/// mirrored refuses once, however many of its brushes the run reaches.
pub(super) fn push_once(session: &mut Session<'_>, problem: String) {
    if !session.problems.contains(&problem) {
        session.problems.push(problem);
    }
}

/// The face line of `brush` on `plane`, read exactly.
pub(super) fn line_on(brush: &Brush, plane: &Plane) -> Option<usize> {
    brush.faces.iter().position(|face| {
        crate::map::exact::face_points(face)
            .and_then(|points| Plane::from_points(&points))
            .is_some_and(|held| &held == plane)
    })
}

/// Each face line of `brush` with its exact plane, in file order. A sound
/// brush has a plane on every line.
pub(super) fn planed(brush: &Brush) -> Vec<(Plane, Face)> {
    brush
        .faces
        .iter()
        .filter_map(|face| {
            let points = crate::map::exact::face_points(face)?;
            Some((Plane::from_points(&points)?, face.clone()))
        })
        .collect()
}

/// The first vertex of `after` that `before` does not hold and that lies
/// off `grid`, as text.
pub(super) fn made_off_grid(before: &Solid, after: &Solid, grid: &Option<Q>) -> Option<String> {
    let step = grid.as_ref()?;
    let old = before.vertices();
    after
        .vertices()
        .into_iter()
        .filter(|vertex| !old.contains(vertex))
        .find(|vertex| vertex.0.iter().any(|value| !on_grid(value, step)))
        .map(point_text)
}

/// The lock test on a solid a run writes, given its face lines: a hit
/// refuses unless `--force-lock`, which notes it.
pub(super) fn lock_written(session: &mut Session<'_>, descriptor: &str, written: &[Face]) {
    let Some(shape) = shape_of_faces(written) else {
        return;
    };
    for hit in session.locks.solid(&shape) {
        if session.common.force_lock {
            session
                .notes
                .notes
                .push(format!("{descriptor}: written inside {hit} (--force-lock)"));
        } else {
            session.problems.push(format!(
                "{descriptor} would lie in {hit}; pass --force-lock only when the author asks \
                 for it"
            ));
        }
    }
}

/// Write `held` as `solid`: each plane `kept` holds keeps that face line,
/// any other takes a new line with `surface`. The old shape and the new
/// pass the lock test first.
pub(super) fn write(
    session: &mut Session<'_>,
    held: Held,
    solid: Solid,
    kept: &[(Plane, Face)],
    given: &[(Plane, [glam::DVec3; 3])],
    surface: impl FnMut(&Plane, &[glam::DVec3; 3]) -> Surface,
) -> bool {
    session.lock(held.object);
    let descriptor = session.describe(held.object);
    let Some(written) = lines(session, &descriptor, &solid, kept, given, surface) else {
        return false;
    };
    match session.run.reshape_brush(held.id, written, solid) {
        Ok(()) => true,
        Err(reason) => {
            session.problems.push(format!("{descriptor}: {reason}"));
            false
        }
    }
}

/// The face lines of `solid` as [`write`] makes them, after the lock test
/// on them. `None` with a problem when a face cannot be printed exactly.
pub(super) fn lines(
    session: &mut Session<'_>,
    descriptor: &str,
    solid: &Solid,
    kept: &[(Plane, Face)],
    given: &[(Plane, [glam::DVec3; 3])],
    surface: impl FnMut(&Plane, &[glam::DVec3; 3]) -> Surface,
) -> Option<Vec<Face>> {
    match faces_with(solid, kept, given, surface) {
        Ok(written) => {
            lock_written(session, descriptor, &written);
            Some(written)
        }
        Err(unprintable) => {
            session.problems.push(format!(
                "{descriptor}: its face on plane {} needs vertex {}, which no number in a map \
                 states exactly; use a --grid its vertices lie on",
                plane_text(&unprintable.plane),
                point_text(&unprintable.vertex)
            ));
            None
        }
    }
}
