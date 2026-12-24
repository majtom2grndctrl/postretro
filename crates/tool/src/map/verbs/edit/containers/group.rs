//! `group`: a new group around the selected objects, or an empty one for
//! `brush` and `add --into` to fill.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashSet;

use super::super::add::last_child;
use super::super::group_ids::GroupIds;
use super::super::{Seams, Session, open, path_and_rest};
use super::carry::{Home, carry, entities_of, gather, remove_emptied, target};
use super::layer::typed_name;
use crate::map::document::NodeId;
use crate::map::output::Output;
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::Refusal;
use crate::map::view::containers::{
    GROUP_CLASS, GROUP_KEY, ID_KEY, LAYER_KEY, LINK_KEY, TB_NAME_KEY, TYPE_KEY,
};
use crate::map::view::{Container, DEFAULT_LAYER, ObjectId};

pub(in crate::map::verbs::edit) fn group(
    args: &Args,
    seams: &Seams<'_>,
) -> Result<Output, Refusal> {
    let (path, terms) = path_and_rest(args, "group")?;
    let name = typed_name(args, "group")?;
    let opening = open(&path)?;
    let mut session = Session::new(&opening, args);
    let selected = if terms.is_empty() {
        Vec::new()
    } else {
        session.select(&terms, args.all)?
    };
    let objects = gather(&mut session, "group", &selected);
    let parent = match args.value("--into") {
        Some(typed) => target(&mut session, typed, &objects)?,
        // TrenchBroom puts the group where the first object was.
        None => Some(
            objects
                .first()
                .and_then(|&first| session.index.view.container_of(first))
                .unwrap_or(DEFAULT_LAYER),
        ),
    };
    let Some(parent) = parent.filter(|_| session.problems.is_empty()) else {
        return session.finish(seams);
    };
    let mut ids = GroupIds::of(&session.run.doc, &opening.opened.text);
    match insert(&mut session, &mut ids, &name, parent, &objects) {
        Ok(home) => {
            let moves: Vec<(ObjectId, Home)> =
                objects.into_iter().map(|object| (object, home)).collect();
            carry(&mut session, &moves);
            remove_emptied(&mut session, &moves);
        }
        Err(reason) => session.problems.push(reason),
    }
    session.finish(seams)
}

/// Write the new group's entity after the last thing in `parent` that
/// `objects` leaves there, with the keys TrenchBroom writes.
fn insert(
    session: &mut Session<'_>,
    ids: &mut GroupIds,
    name: &str,
    parent: Container,
    objects: &[ObjectId],
) -> Result<Home, String> {
    let id = ids.next("new group")?;
    let mut properties = vec![
        ("classname", GROUP_CLASS.to_string()),
        (TYPE_KEY, "_tb_group".to_string()),
        (TB_NAME_KEY, name.to_string()),
        (ID_KEY, id.to_string()),
        (LINK_KEY, ids.link()),
    ];
    let view = &session.index.view;
    match parent {
        Container::Group(group) => {
            properties.push((GROUP_KEY, view.groups[group].id.to_string()));
        }
        Container::Layer(layer) => {
            if let Some(id) = view.layers[layer].id {
                properties.push((LAYER_KEY, id.to_string()));
            }
        }
    }
    let leaves: HashSet<NodeId> = objects
        .iter()
        .flat_map(|&object| entities_of(session, object))
        .collect();
    let after = last_child(&session.index, parent, |id| !leaves.contains(&id));
    let position = after
        .and_then(|id| session.run.entity_position(id))
        .map_or(usize::MAX, |at| at + 1);
    let properties = properties
        .into_iter()
        .map(|(key, value)| (key.to_string(), value))
        .collect();
    let entity = session.run.doc.new_entity(properties);
    let home = Home::Made {
        entity: entity.id,
        id,
        parent,
    };
    session.run.insert_entity(position, entity);
    Ok(home)
}
