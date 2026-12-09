//! `move`: point entities, brush entities, brushes and groups, by a vector,
//! with texture lock always on. A moved group's `_tb_transformation`, and
//! every nested group's, composes the translation.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::DVec3;

use super::remove::{mirrored, outermost};
use super::{Seams, Session, entity_node, open, path_and_rest};
use crate::map::document::NodeId;
use crate::map::edit::lock::shape_of;
use crate::map::edit::ops::parse_vector;
use crate::map::output::Output;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::verbs::args::Args;
use crate::map::verbs::{Refusal, usage};
use crate::map::view::{ObjectId, Owner};

/// `x,y,z`.
fn vector(text: &str) -> Option<DVec3> {
    parse_vector(&text.replace(',', " ")).filter(|_| text.contains(','))
}

pub(super) fn move_(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let (path, mut terms) = path_and_rest(args, "move")?;
    let delta = match terms
        .pop()
        .as_deref()
        .map(|text| (text.to_string(), vector(text)))
    {
        Some((_, Some(delta))) => delta,
        Some((text, None)) => {
            return Err(usage(format!(
                "move needs a selection and a vector x,y,z last, not `{text}`"
            )));
        }
        None => return Err(usage("move needs a selection and a vector x,y,z")),
    };
    if terms.is_empty() {
        return Err(usage("move needs a selection and a vector x,y,z"));
    }
    let opening = open(&path)?;
    let sizes = TextureSizes::for_map(std::path::Path::new(&path));
    let mut session = Session::new(&opening, args);
    let selected = session.select(&terms, args.all)?;
    let objects = outermost(&session.index, &selected);

    // Each selected object by the vector, then its copy in every other
    // instance of a link it sits inside, by the vector turned into that
    // instance's frame. A whole instance moves alone.
    let mut work: Vec<(ObjectId, DVec3)> = Vec::new();
    for object in objects {
        if work.iter().any(|&(done, _)| done == object) {
            continue;
        }
        work.push((object, delta));
        match mirrored(&session, object) {
            Ok(copies) => {
                for (copy, motion) in copies {
                    if !work.iter().any(|&(done, _)| done == copy) {
                        work.push((copy, motion.vector(delta)));
                    }
                }
            }
            Err(reason) => session.problems.push(reason),
        }
    }
    let work = once_each(&session, work);

    // What each object moves: point entities, brushes and groups by node.
    let mut points: Vec<(ObjectId, NodeId, DVec3)> = Vec::new();
    let mut brushes: Vec<(NodeId, DVec3)> = Vec::new();
    let mut groups: Vec<(NodeId, DVec3)> = Vec::new();
    for (object, delta) in work {
        let index = &session.index;
        let view = &index.view;
        let brush_node = |brush: usize| {
            let (entity, held) = view.brushes[brush].source;
            view.document.entities[entity].brushes[held].id
        };
        let entity_parts = |entity: usize, points: &mut Vec<_>, brushes: &mut Vec<_>| {
            let held = &view.entities[entity];
            if held.is_brush_entity() {
                brushes.extend(held.brushes.clone().map(|brush| (brush_node(brush), delta)));
            } else {
                let id = entity_node(index, ObjectId::Entity(entity)).expect("an entity");
                points.push((ObjectId::Entity(entity), id, delta));
            }
        };
        match object {
            ObjectId::Worldspawn | ObjectId::Layer(_) | ObjectId::Face(_) => {
                let problem = format!(
                    "{} cannot move; move entities, brushes or groups",
                    session.describe(object)
                );
                session.problems.push(problem);
                continue;
            }
            ObjectId::Entity(entity) => entity_parts(entity, &mut points, &mut brushes),
            ObjectId::Region(region) => {
                for &entity in &index.meta.regions[region].entities {
                    entity_parts(entity, &mut points, &mut brushes);
                }
            }
            ObjectId::Brush(brush) => brushes.push((brush_node(brush), delta)),
            ObjectId::Group(group) => {
                if session.links.is_instance(group)
                    && let Err(reason) = session.links.touch_instance(view.document, group)
                {
                    session.problems.push(reason);
                }
                groups.push((view.document.entities[view.groups[group].source].id, delta));
                for (other, held) in view.groups.iter().enumerate() {
                    if index.contains(group, ObjectId::Group(other)) {
                        groups.push((view.document.entities[held.source].id, delta));
                    }
                }
                for entity in 0..view.entities.len() {
                    if index.contains(group, ObjectId::Entity(entity)) {
                        entity_parts(entity, &mut points, &mut brushes);
                    }
                }
                for (brush, held) in view.brushes.iter().enumerate() {
                    if held.owner == Owner::World && index.contains(group, ObjectId::Brush(brush)) {
                        brushes.push((brush_node(brush), delta));
                    }
                }
            }
        }
        session.lock(object);
    }

    let size = |texture: &str| sizes.size(texture);
    for (object, id, delta) in points {
        if let Err(reason) = session.run.translate_origin(id, delta) {
            let problem = format!("{}: {reason}", session.describe(object));
            session.problems.push(problem);
            continue;
        }
        let origin = session
            .run
            .entity(id)
            .and_then(|entity| entity.property("origin"))
            .and_then(parse_vector);
        if let Some(origin) = origin {
            let hits = session.locks.point(origin);
            to_place(&mut session, object, hits);
        }
    }
    for (id, delta) in brushes {
        if let Err(reason) = session.run.translate_brush(id, delta, size) {
            session.problems.push(reason);
            continue;
        }
        let shape = session
            .run
            .doc
            .brush_position(id)
            .and_then(|(entity, held)| shape_of(&session.run.doc.entities[entity].brushes[held]));
        if let Some(shape) = shape {
            let hits = session.locks.solid(&shape);
            let object = brush_object(&session, id);
            to_place(&mut session, object, hits);
        }
    }
    for (id, delta) in groups {
        if let Err(reason) = session.run.translate_group(id, delta) {
            session.problems.push(reason);
        }
    }
    session.finish(seams)
}

/// `work` without each object a group in it takes along, directly or as
/// a mirrored copy, so that object moves once, with the group. A whole
/// linked instance between them keeps it: the instance's move shifts its
/// frame, and the object still takes its own move inside that frame.
fn once_each(session: &Session<'_>, work: Vec<(ObjectId, DVec3)>) -> Vec<(ObjectId, DVec3)> {
    let index = &session.index;
    let frames: Vec<usize> = session
        .links
        .links
        .iter()
        .flat_map(|link| &link.instances)
        .map(|instance| instance.group)
        .collect();
    let groups: Vec<usize> = work
        .iter()
        .filter_map(|&(object, _)| match object {
            ObjectId::Group(group) => Some(group),
            _ => None,
        })
        .collect();
    let taken = |object: ObjectId| {
        groups.iter().any(|&group| {
            ObjectId::Group(group) != object
                && index.contains(group, object)
                && !frames.iter().any(|&frame| {
                    (frame == group || index.contains(group, ObjectId::Group(frame)))
                        && index.contains(frame, object)
                })
        })
    };
    work.into_iter()
        .filter(|&(object, _)| !taken(object))
        .collect()
}

/// The brush `id` as read.
fn brush_object(session: &Session<'_>, id: NodeId) -> ObjectId {
    let view = &session.index.view;
    (0..view.brushes.len())
        .find(|&brush| {
            let (entity, held) = view.brushes[brush].source;
            view.document.entities[entity].brushes[held].id == id
        })
        .map_or(ObjectId::Worldspawn, ObjectId::Brush)
}

/// The lock test at an object's new place.
fn to_place(session: &mut Session<'_>, object: ObjectId, hits: Vec<crate::map::edit::lock::Hit>) {
    let descriptor = session.describe(object);
    for hit in hits {
        if session.common.force_lock {
            session
                .notes
                .notes
                .push(format!("{descriptor}: moved into {hit} (--force-lock)"));
        } else {
            session.problems.push(format!(
                "{descriptor} would move into {hit}; pass --force-lock only when the author asks for it"
            ));
        }
    }
}
