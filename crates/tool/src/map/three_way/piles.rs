//! What a merge puts in one place that neither side had there: two brushes
//! that share space, two lights on one spot, a light inside a wall.
//!
//! See: context/lib/build_pipeline.md §Merge

use glam::DVec3;

use super::after::After;
use super::subject::Who;
use super::things::meets;
use crate::map::carried_lights::MOVER_CLASS;
use crate::map::geometry::Hull;
use crate::map::index::Index;
use crate::map::view::{Bounds, ObjectId, Owner};

/// Two origins nearer than this are one spot.
const SPOT: f64 = 0.05;

/// Two objects, by their numbers, that the merge put in one place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Pile(pub(super) usize, pub(super) usize);

/// One brush or point entity, where a map has it.
struct Body<'x> {
    subject: usize,
    place: Place<'x>,
    bounds: Bounds,
    /// Per side, whether the side has it as the result does.
    as_side: [bool; 2],
}

enum Place<'x> {
    Point(DVec3),
    /// What nothing stands inside: a loose brush, or a mover's.
    Solid(&'x Hull),
    /// A brush that bounds a space, which only another of its class can be
    /// in the way of.
    Volume(&'x Hull, &'x str),
}

impl Place<'_> {
    /// Whether the two take up the same space. Planes in another order may
    /// say no.
    fn is_as(&self, other: &Self) -> bool {
        let same = |a: &Hull, b: &Hull| {
            a.faces.len() == b.faces.len()
                && a.faces.iter().zip(&b.faces).all(|(a, b)| {
                    a.plane.normal.abs_diff_eq(b.plane.normal, 1e-9)
                        && (a.plane.distance - b.plane.distance).abs() < 1e-6
                })
        };
        match (self, other) {
            (Self::Point(a), Self::Point(b)) => a.abs_diff_eq(*b, 1e-6),
            (Self::Solid(a), Self::Solid(b)) => same(a, b),
            (Self::Volume(a, class), Self::Volume(b, other)) => class == other && same(a, b),
            _ => false,
        }
    }

    fn is_in(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Point(a), Self::Point(b)) => a.abs_diff_eq(*b, SPOT),
            (Self::Point(at), Self::Solid(hull)) | (Self::Solid(hull), Self::Point(at)) => {
                inside(hull, *at)
            }
            (Self::Solid(a), Self::Solid(b)) => a.overlaps(b),
            (Self::Volume(a, class), Self::Volume(b, other)) => class == other && a.overlaps(b),
            _ => false,
        }
    }
}

/// Whether `point` is inside `hull`, not on its surface, where a light on a
/// wall stands.
fn inside(hull: &Hull, point: DVec3) -> bool {
    hull.faces
        .iter()
        .all(|face| face.plane.offset(point) < -SPOT)
}

fn place<'x>(index: &'x Index<'_>, object: ObjectId) -> Option<(Place<'x>, Bounds)> {
    let view = &index.view;
    match object {
        ObjectId::Entity(entity) => {
            let at = view.entities[entity].origin?;
            Some((Place::Point(at), Bounds { min: at, max: at }))
        }
        ObjectId::Brush(brush) => {
            let held = &view.brushes[brush];
            let hull = held.hull?;
            let place = match held.owner {
                Owner::World => Place::Solid(hull),
                Owner::Entity(entity) => match view.entity(entity).classname() {
                    MOVER_CLASS => Place::Solid(hull),
                    class => Place::Volume(hull, class),
                },
            };
            Some((place, held.bounds))
        }
        _ => None,
    }
}

/// Each pair that stands in one place in the result, and stood so on neither
/// side.
pub(super) fn find(after: &After<'_, '_>) -> Vec<Pile> {
    let subjects = after.subjects;
    let mut bodies: Vec<Body<'_>> = (0..subjects.all.len())
        .filter_map(|subject| {
            let (place, bounds) = place(after.index, after.object(subject)?)?;
            let as_side = Who::BOTH.map(|who| {
                let file = after.subjects.side(who).file;
                let held = after.subjects.all[subject].of(who);
                let held = held.and_then(|object| self::place(file, object));
                held.is_some_and(|(held, _)| held.is_as(&place))
            });
            Some(Body {
                subject,
                place,
                bounds,
                as_side,
            })
        })
        .collect();
    bodies.sort_by(|a, b| a.bounds.min.x.total_cmp(&b.bounds.min.x));
    // How far what starts before each one reaches, so that a search back can
    // stop.
    let mut reach = f64::NEG_INFINITY;
    let reaches: Vec<f64> = bodies
        .iter()
        .map(|body| {
            reach = reach.max(body.bounds.max.x);
            reach
        })
        .collect();
    // Of a new pair, each side lacks one: look from those of the side that
    // lacks fewer.
    let lacking = [0, 1].map(|side| bodies.iter().filter(|body| !body.as_side[side]).count());
    let side = usize::from(lacking[1] < lacking[0]);
    let mut found = Vec::new();
    for (at, body) in bodies.iter().enumerate() {
        if body.as_side[side] {
            continue;
        }
        let first = reaches.partition_point(|&reach| reach < body.bounds.min.x - SPOT);
        let others = bodies[first..].iter().enumerate();
        for (other, held) in others.map(|(number, held)| (first + number, held)) {
            if held.bounds.min.x > body.bounds.max.x + SPOT {
                break;
            }
            // A pair of two such is found from both.
            if other == at || (!held.as_side[side] && other < at) {
                continue;
            }
            let is_new = [0, 1]
                .iter()
                .all(|&side| !(body.as_side[side] && held.as_side[side]));
            if is_new
                && near(&body.bounds, &held.bounds)
                && body.place.is_in(&held.place)
                && !stood_so(after, body.subject, held.subject)
            {
                let (a, b) = (body.subject, held.subject);
                found.push(Pile(a.min(b), a.max(b)));
            }
        }
    }
    found.sort_unstable();
    found
}

/// Whether the boxes of two bodies come near each other.
fn near(a: &Bounds, b: &Bounds) -> bool {
    let slack = DVec3::splat(SPOT);
    let wide = Bounds {
        min: a.min - slack,
        max: a.max + slack,
    };
    meets(&wide, b)
}

/// Whether the two stood in one place on a side too.
fn stood_so(after: &After<'_, '_>, a: usize, b: usize) -> bool {
    Who::BOTH.into_iter().any(|who| {
        let index = after.subjects.side(who).file;
        let place = |subject: usize| place(index, after.subjects.all[subject].of(who)?);
        match (place(a), place(b)) {
            (Some((a, _)), Some((b, _))) => a.is_in(&b),
            _ => false,
        }
    })
}
