//! What a merge does in a region a side locked. An edit there was refused
//! on the side that had the lock; the other side never saw it.
//!
//! See: context/lib/build_pipeline.md §Merge

use glam::DVec3;

use super::after::After;
use super::subject::Who;
use crate::map::document::Brush;
use crate::map::edit::lock::{Hit, Locks, brush_shape, shape_of};
use crate::map::exact::Solid;
use crate::map::geometry::{Hull, Plane};
use crate::map::index::Index;
use crate::map::view::ObjectId;

/// An object the merge changes in a locked region.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Locked {
    pub(super) subject: usize,
    /// The regions, as an edit names them.
    pub(crate) hits: Vec<Hit>,
    /// The side that newly locked them; `None` where the merge alone carries
    /// the object there.
    pub(crate) by: Option<Who>,
}

pub(super) fn find(after: &After<'_, '_>) -> Vec<Locked> {
    let mut found = Vec::new();
    for who in Who::BOTH {
        newly_locked(after, who, &mut found);
    }
    carried(after, &mut found);
    found.sort_by_key(|held| held.subject);
    found
}

/// A space one side locks that the base does not.
struct Gained {
    hit: Hit,
    pieces: Vec<Hull>,
}

/// What the result has otherwise than `who`'s file, in the space `who`
/// newly locked.
fn newly_locked(after: &After<'_, '_>, who: Who, found: &mut Vec<Locked>) {
    let subjects = after.subjects;
    let file = subjects.side(who).file;
    let gained = gained(subjects.base.index, file);
    if gained.is_empty() {
        return;
    }
    let was_locked = Locks::of(subjects.base.index);
    let is_group = |&subject: &usize| matches!(subjects.all[subject].any(), ObjectId::Group(_));
    let (groups, others): (Vec<usize>, Vec<usize>) = (0..subjects.all.len()).partition(is_group);
    for subject in others.into_iter().chain(groups) {
        // What changed in a group says it for the group.
        let is_told = |held: &Locked| subjects.is_in(who, held.subject, subject);
        if after.is_as(who, subject) || found.iter().any(is_told) {
            continue;
        }
        let stood = subjects.all[subject].of(who);
        let stood = stood.map_or(Vec::new(), |object| places(file, object));
        let stands = after.object(subject);
        let stands = stands.map_or(Vec::new(), |object| places(after.index, object));
        let mut hits: Vec<Hit> = Vec::new();
        for place in stood.iter().chain(&stands) {
            for region in &gained {
                let meets = region.pieces.iter().any(|piece| match place {
                    // On the edge of what was locked before, it was judged.
                    Place::Point(at) => piece.holds(*at) && was_locked.point(*at).is_empty(),
                    Place::Solid(shape) => piece.overlaps(shape),
                });
                if meets && !hits.contains(&region.hit) {
                    hits.push(region.hit.clone());
                }
            }
        }
        if !hits.is_empty() {
            found.push(Locked {
                subject,
                hits,
                by: Some(who),
            });
        }
    }
}

/// What stands where it stood on neither side, in any region the result
/// locks.
fn carried(after: &After<'_, '_>, found: &mut Vec<Locked>) {
    let locks = Locks::of(after.index);
    for subject in 0..after.subjects.all.len() {
        let text = after.place(None, subject);
        let is_new = text.is_some()
            && Who::BOTH
                .into_iter()
                .all(|who| after.place(Some(who), subject) != text);
        if !is_new {
            continue;
        }
        let object = after.object(subject).expect("the result has it");
        let hits = locks.object(after.index, object);
        let known = |held: &Locked| held.subject == subject;
        if !hits.is_empty() && !found.iter().any(known) {
            found.push(Locked {
                subject,
                hits,
                by: None,
            });
        }
    }
}

enum Place {
    Point(DVec3),
    Solid(Hull),
}

/// Where an object is: a brush entity is where its brushes are, and a group
/// where all it holds is, as for an edit.
fn places(index: &Index<'_>, object: ObjectId) -> Vec<Place> {
    let view = &index.view;
    let solid = |brush: usize| brush_shape(index, brush).map(Place::Solid);
    match object {
        ObjectId::Entity(entity) => match view.entities[entity].origin {
            Some(origin) => vec![Place::Point(origin)],
            None => (view.entities[entity].brushes.clone())
                .filter_map(solid)
                .collect(),
        },
        ObjectId::Brush(brush) => solid(brush).into_iter().collect(),
        ObjectId::Group(group) => view
            .whole_objects()
            .filter(|held| matches!(held, ObjectId::Entity(_) | ObjectId::Brush(_)))
            .filter(|&held| index.contains(group, held))
            .flat_map(|held| places(index, held))
            .collect(),
        _ => Vec::new(),
    }
}

/// The brushes of a map's locked regions, each with what names its region.
fn locked<'i>(index: &'i Index<'_>) -> Vec<(Hit, &'i Brush)> {
    let view = &index.view;
    let mut found = Vec::new();
    for region in index.meta.regions.iter().filter(|region| region.locked) {
        let label = region.name.clone();
        let label = label.unwrap_or_else(|| index.descriptor(region.object).to_string());
        for &entity in &region.entities {
            for brush in view.entities[entity].brushes.clone() {
                let (source, at) = view.brushes[brush].source;
                let hit = Hit {
                    region: label.clone(),
                    open_brush: None,
                };
                found.push((hit, &view.document.entities[source].brushes[at]));
            }
        }
    }
    found
}

/// The space `side` locks less what `base` does. A brush that is no closed
/// solid counts whole, by the box of its face points.
fn gained(base: &Index<'_>, side: &Index<'_>) -> Vec<Gained> {
    let before: Vec<Solid> = locked(base)
        .into_iter()
        .filter_map(|(_, brush)| Solid::of_brush(brush).ok())
        .collect();
    let mut gained = Vec::new();
    for (hit, brush) in locked(side) {
        let pieces = match Solid::of_brush(brush) {
            Ok(solid) => {
                let left = before.iter().fold(vec![solid], |left, taken| {
                    left.into_iter()
                        .flat_map(|piece| without(piece, taken))
                        .collect()
                });
                left.iter().filter_map(hull).collect()
            }
            Err(_) => shape_of(brush).into_iter().collect::<Vec<Hull>>(),
        };
        if !pieces.is_empty() {
            gained.push(Gained { hit, pieces });
        }
    }
    gained
}

/// `solid` less `taken`, as convex pieces.
fn without(solid: Solid, taken: &Solid) -> Vec<Solid> {
    if solid.intersection(taken).is_none() {
        return vec![solid];
    }
    let mut pieces = Vec::new();
    let mut rest = Some(solid);
    for plane in &taken.planes {
        let Some(left) = rest.take() else {
            break;
        };
        let (inside, outside) = left.split(plane);
        pieces.extend(outside);
        rest = inside;
    }
    pieces
}

fn hull(solid: &Solid) -> Option<Hull> {
    let planes: Vec<Option<Plane>> = solid
        .planes
        .iter()
        .zip(&solid.faces)
        .map(|(plane, face)| {
            let normal = plane.unit_normal();
            let distance = normal.dot(face.first()?.approx());
            Some(Plane { normal, distance })
        })
        .collect();
    Hull::of(&planes)
}
