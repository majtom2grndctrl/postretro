//! The refusal of what would land past the farthest coordinate the tool
//! reads a solid at. A brush there reads as open, so the run could neither
//! test it nor report it for what it is. An object already past may stay so.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashMap;

use glam::DVec3;
use num_traits::{Signed, ToPrimitive};

use super::Session;
use super::rigid::{Part, Parts, once};
use crate::map::document::NodeId;
use crate::map::edit::facing::carried_origin;
use crate::map::edit::lock::shape_of;
use crate::map::edit::ops::parse_vector;
use crate::map::exact::{Point, Q};
use crate::map::geometry::MAX_COORDINATE;
use crate::map::merge_brushes::linked::Motion;
use crate::map::view::ObjectId;

fn is_past(point: DVec3) -> bool {
    point.abs().max_element() > MAX_COORDINATE
}

/// Refuse each point entity and brush of `parts` that its motions take past
/// the limit.
pub(super) fn refuse_landing(session: &mut Session<'_>, parts: &Parts) {
    let mut problems = Vec::new();
    for parts in [&parts.points, &parts.brushes] {
        let mut motions: HashMap<NodeId, Motion> = HashMap::new();
        for part in parts {
            motions
                .entry(part.id)
                .and_modify(|motion| *motion = part.motion.after(motion))
                .or_insert(part.motion);
        }
        for part in once(parts) {
            let motion = &motions[&part.id];
            let landed = |point: DVec3| match part.object {
                // A class of unknown box refuses the turn itself.
                ObjectId::Entity(entity) => {
                    let entity = session.index.view.entity(entity);
                    let class = session.opening.definitions.of_entity(entity);
                    carried_origin(motion, &class, point).unwrap_or(point)
                }
                _ => motion.point(point),
            };
            let points = within_reach(session, part);
            if points.into_iter().any(|point| is_past(landed(point))) {
                problems.push(problem(session, part));
            }
        }
    }
    session.problems.append(&mut problems);
}

/// Refuse a row of `count` copies of `parts`, each a `step` past the last,
/// that would leave the limit, naming the first copy to. Copies move alike,
/// so where the row ends answers for all of it, but for what a copied
/// instance gains on the way: see [`refuse_gained`].
pub(super) fn refuse_row(session: &mut Session<'_>, parts: &Parts, step: &Point, count: u32) {
    let mut first: Option<(u32, Part)> = None;
    for part in parts.points.iter().chain(&parts.brushes) {
        // A linked copy steps along its own frame's axes.
        let step = match part.copy {
            None => Some(step.clone()),
            Some(_) => exact(part.motion.translation),
        };
        let past = step.and_then(|step| first_past(&within_reach(session, part), &step));
        if let Some(number) = past
            && number <= count
            && first.is_none_or(|(held, _)| number < held)
        {
            first = Some((number, *part));
        }
    }
    if let Some((number, part)) = first {
        let copy = Part {
            number: Some(number),
            ..part
        };
        let problem = row_problem(session, &copy);
        session.problems.push(problem);
    }
}

/// Refuse each member copy this run made that `parts`, a copied group's,
/// copy again past the limit: it stands a member's steps from its source
/// before the group's. One line says it of each group.
pub(super) fn refuse_gained(session: &mut Session<'_>, parts: &Parts) {
    let gained = |part: &&Part| matches!(part.object, ObjectId::Group(_));
    let mut problems = Vec::new();
    for part in parts.points.iter().chain(&parts.brushes).filter(gained) {
        let origin = || parse_vector(session.run.entity(part.read)?.property("origin")?);
        let points: Vec<DVec3> = match session.run.brush(part.read) {
            Some(brush) => shape_of(brush).map_or(Vec::new(), |hull| hull.vertices().collect()),
            None => origin().into_iter().collect(),
        };
        // A member already past copies past: see `within_reach`.
        if points.iter().any(|&point| is_past(point)) {
            continue;
        }
        if points
            .iter()
            .any(|&point| is_past(part.motion.point(point)))
        {
            let problem = row_problem(session, part);
            if !problems.contains(&problem) {
                problems.push(problem);
            }
        }
    }
    session.problems.append(&mut problems);
}

fn row_problem(session: &Session<'_>, part: &Part) -> String {
    let problem = problem(session, part);
    format!("{problem}; pass a smaller --count or --by")
}

fn problem(session: &Session<'_>, part: &Part) -> String {
    format!(
        "{} would land past {MAX_COORDINATE}, the farthest coordinate the tool reads a solid at",
        part.named(session)
    )
}

/// The points that say where `part` stands as read: an origin, or a brush's
/// vertices. None when one is past the limit already.
fn within_reach(session: &Session<'_>, part: &Part) -> Vec<DVec3> {
    let view = &session.index.view;
    let points: Vec<DVec3> = match part.object {
        ObjectId::Entity(entity) => view.entities[entity].origin.into_iter().collect(),
        ObjectId::Brush(brush) => {
            let held = &view.brushes[brush];
            match &held.hull {
                Some(hull) => hull.vertices().collect(),
                None => vec![held.bounds.min, held.bounds.max],
            }
        }
        _ => Vec::new(),
    };
    if points.iter().any(|&point| is_past(point)) {
        return Vec::new();
    }
    points
}

/// The least whole number of times `step` takes one of `points`, all within
/// the limit, past it.
fn first_past(points: &[DVec3], step: &Point) -> Option<u32> {
    let limit = Q::from_float(MAX_COORDINATE)?;
    let low = points.iter().copied().reduce(DVec3::min)?;
    let high = points.iter().copied().reduce(DVec3::max)?;
    let (low, high) = (exact(low)?, exact(high)?);
    (0..3)
        .filter_map(|axis| {
            let by = &step.0[axis];
            let room = if by.is_positive() {
                &limit - &high.0[axis]
            } else if by.is_negative() {
                &limit + &low.0[axis]
            } else {
                return None;
            };
            let within = (room / by.abs()).floor().to_integer();
            // Past every `u32`, no count reaches it.
            within.to_u32()?.checked_add(1)
        })
        .min()
}

fn exact(point: DVec3) -> Option<Point> {
    let [x, y, z] = point.to_array().map(Q::from_float);
    Some(Point([x?, y?, z?]))
}
