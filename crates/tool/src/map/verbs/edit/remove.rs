//! `remove`: entities, brushes, groups with their members, and notes.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::{Map, Opening, Session, entity_node};
use crate::map::index::Index;
use crate::map::merge_brushes::linked::Motion;
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::view::{ObjectId, Owner};

pub(super) fn remove<'a>(args: &Args, map: &'a Map) -> Result<Session<'a>, Refusal> {
    let terms = args.positionals.clone();
    if terms.is_empty() {
        return Err(usage("remove needs a selection"));
    }
    let opening = map.open()?;
    run(opening, args, &terms)
}

fn run<'a>(opening: &'a Opening, args: &Args, terms: &[String]) -> Result<Session<'a>, Refusal> {
    let mut session = Session::new(opening, args);
    let selected = session.select(terms, args.all)?;
    let objects = outermost(&session.index, &selected);
    let view = &session.index.view;

    // A brush entity's brushes may go only with the entity itself.
    for (entity, held) in view.entities.iter().enumerate() {
        if held.is_brush_entity()
            && !objects.contains(&ObjectId::Entity(entity))
            && !held.brushes.is_empty()
            && held
                .brushes
                .clone()
                .all(|brush| objects.contains(&ObjectId::Brush(brush)))
        {
            let problem = format!(
                "removing every brush of {} leaves it with none; remove the entity instead",
                session.describe(ObjectId::Entity(entity))
            );
            session.problems.push(problem);
        }
    }

    // Each selected object, then its copy in every other instance of a
    // link it sits inside. A whole instance goes alone.
    let mut work: Vec<ObjectId> = Vec::new();
    for object in objects {
        if work.contains(&object) {
            continue;
        }
        work.push(object);
        match linked_copies(&session, object) {
            Ok(copies) => {
                for (copy, _) in copies {
                    if !work.contains(&copy) {
                        work.push(copy);
                    }
                }
            }
            Err(reason) => session.problems.push(reason),
        }
    }

    for object in work {
        let descriptor = session.describe(object);
        match object {
            ObjectId::Worldspawn => {
                session
                    .problems
                    .push("worldspawn cannot be removed".to_string());
            }
            ObjectId::Layer(_) => session.problems.push(format!(
                "{descriptor} is a layer; layers are the author's to remove in TrenchBroom"
            )),
            ObjectId::Face(_) => session
                .problems
                .push(format!("{descriptor} is a face; remove its brush instead")),
            ObjectId::Entity(_) => {
                session.lock(object);
                let id = entity_node(&session.index, object).expect("an entity");
                if session.run.entity(id).is_some()
                    && let Err(reason) = session.run.remove_entity(id)
                {
                    session.problems.push(reason);
                }
            }
            ObjectId::Region(region) => {
                session.lock(object);
                let entities = session.index.meta.regions[region].entities.clone();
                for entity in entities {
                    let id =
                        entity_node(&session.index, ObjectId::Entity(entity)).expect("an entity");
                    if session.run.entity(id).is_some()
                        && let Err(reason) = session.run.remove_entity(id)
                    {
                        session.problems.push(reason);
                    }
                }
            }
            ObjectId::Brush(brush) => {
                session.lock(object);
                let (entity, held) = session.index.view.brushes[brush].source;
                let id = session.index.view.document.entities[entity].brushes[held].id;
                if session.run.doc.brush_position(id).is_some()
                    && let Err(reason) = session.run.remove_brush(id)
                {
                    session.problems.push(reason);
                }
            }
            ObjectId::Group(group) => {
                session.lock(object);
                if session.links.is_instance(group) {
                    let document = session.index.view.document;
                    if let Err(reason) = session.links.touch_instance(document, group) {
                        session.problems.push(reason);
                    }
                }
                for id in group_entities(&session.index, group) {
                    if session.run.entity(id).is_some()
                        && let Err(reason) = session.run.remove_entity(id)
                    {
                        session.problems.push(reason);
                    }
                }
            }
        }
    }
    Ok(session)
}

/// The copies of `object` in the other instances of the link it sits
/// inside: none for an object outside every link, or a whole instance.
pub(super) fn linked_copies(
    session: &Session<'_>,
    object: ObjectId,
) -> Result<Vec<(ObjectId, Motion)>, String> {
    let view = &session.index.view;
    let (entity, brush) = match object {
        ObjectId::Entity(entity) => (view.entities[entity].source, None),
        ObjectId::Group(group) if !session.links.is_instance(group) => {
            (view.groups[group].source, None)
        }
        ObjectId::Brush(brush) => {
            let (entity, held) = view.brushes[brush].source;
            (entity, Some(held))
        }
        _ => return Ok(Vec::new()),
    };
    let Some(place) = session.links.place(entity) else {
        return Ok(Vec::new());
    };
    let counterparts = session.links.counterparts(view.document, place)?;
    Ok(counterparts
        .iter()
        .filter_map(|counterpart| {
            let copy = match brush {
                Some(held) => Some(session.brush_object(counterpart.entity, held)),
                None => session.object_of(counterpart.entity),
            };
            copy.map(|copy| (copy, counterpart.motion))
        })
        .collect())
}

/// `selected` with each region as its entities, so a group takes the pieces of
/// one that stand in it.
pub(super) fn without_regions(index: &Index<'_>, selected: &[ObjectId]) -> Vec<ObjectId> {
    let of = |&object: &ObjectId| match object {
        ObjectId::Region(region) => index.meta.regions[region]
            .entities
            .iter()
            .map(|&entity| ObjectId::Entity(entity))
            .collect(),
        _ => vec![object],
    };
    selected.iter().flat_map(of).collect()
}

/// The selection without objects a selected container takes with it: a
/// member of a selected group at any depth, a brush of a selected entity.
/// Each object once, in selection order.
pub(super) fn outermost(index: &Index<'_>, selected: &[ObjectId]) -> Vec<ObjectId> {
    let view = &index.view;
    let groups: Vec<usize> = selected
        .iter()
        .filter_map(|object| match object {
            ObjectId::Group(group) => Some(*group),
            _ => None,
        })
        .collect();
    let mut out: Vec<ObjectId> = Vec::new();
    for &object in selected {
        if out.contains(&object) {
            continue;
        }
        if groups.iter().any(|&group| index.contains(group, object)) {
            continue;
        }
        let owner_selected = match object {
            ObjectId::Brush(brush) => match view.brushes[brush].owner {
                Owner::Entity(entity) => selected.contains(&ObjectId::Entity(entity)),
                Owner::World => false,
            },
            ObjectId::Face(face) => selected.contains(&ObjectId::Brush(view.faces[face].brush)),
            _ => false,
        };
        if !owner_selected {
            out.push(object);
        }
    }
    out
}

/// The document entities a group's removal takes: the group's own, every
/// nested group's, and every member entity's, at any depth.
pub(super) fn group_entities(index: &Index<'_>, group: usize) -> Vec<crate::map::document::NodeId> {
    let view = &index.view;
    let document = view.document;
    let mut positions = vec![view.groups[group].source];
    for (other, held) in view.groups.iter().enumerate() {
        if index.contains(group, ObjectId::Group(other)) {
            positions.push(held.source);
        }
    }
    for (entity, held) in view.entities.iter().enumerate() {
        if index.contains(group, ObjectId::Entity(entity)) {
            positions.push(held.source);
        }
    }
    positions.sort_unstable();
    positions.dedup();
    positions
        .into_iter()
        .map(|position| document.entities[position].id)
        .collect()
}
