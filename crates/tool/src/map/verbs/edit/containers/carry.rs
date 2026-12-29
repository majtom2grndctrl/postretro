//! What `group`, `put` and `ungroup` share: the objects a selection takes,
//! what refuses, and moving objects to another group or layer as TrenchBroom
//! reparents them. Each goes after the last thing its new container holds,
//! and an entity keeps its text but for the key that names the container.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashMap;

use super::super::add::{self, last_child};
use super::super::remove::{group_entities, outermost, without_regions};
use super::super::{Session, entity_node};
use crate::map::blocked::Blocked;
use crate::map::document::NodeId;
use crate::map::verbs::refusal::Refusal;
use crate::map::view::containers::{GROUP_KEY, LAYER_KEY};
use crate::map::view::{Container, ObjectId, Owner};

/// Where an object goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Home {
    /// A group or layer of the map as read.
    Read(Container),
    /// A group this run made inside `parent`.
    Made {
        entity: NodeId,
        id: u64,
        parent: Container,
    },
}

/// The objects `selected` takes into another container: whole groups,
/// whole entities, and brushes no entity owns, each once. A brush of a
/// brush entity takes the entity, as TrenchBroom's Group does, and the run
/// notes it. Anything that sits in no container, or may not leave the one
/// it is in, joins the run's problems.
pub(super) fn gather(
    session: &mut Session<'_>,
    verb: &str,
    selected: &[ObjectId],
) -> Vec<ObjectId> {
    let mut taken = Vec::new();
    let selected = without_regions(&session.index, selected);
    for object in outermost(&session.index, &selected) {
        let named = session.describe(object);
        let view = &session.index.view;
        let whole = match object {
            ObjectId::Worldspawn => {
                session.problems.push(format!(
                    "worldspawn stays where it is; {verb} takes its brushes by descriptor"
                ));
                continue;
            }
            ObjectId::Layer(_) => {
                session.problems.push(format!(
                    "{named} is a layer, and nothing holds a layer; {verb} takes what it holds, \
                     by members:<name>"
                ));
                continue;
            }
            ObjectId::Face(_) => {
                session
                    .problems
                    .push(format!("{named} is a face; name its brush instead"));
                continue;
            }
            ObjectId::Brush(brush) => match view.brushes[brush].owner {
                Owner::Entity(entity) => {
                    let whole = ObjectId::Entity(entity);
                    if !taken.contains(&whole) {
                        let count = view.entities[entity].brushes.len();
                        let brushes = if count == 1 { "brush" } else { "brushes" };
                        let note = format!(
                            "{} goes whole, with its {count} {brushes}: {named} is part of it",
                            session.describe(whole)
                        );
                        session.notes.notes.push(note);
                    }
                    whole
                }
                Owner::World => object,
            },
            ObjectId::Entity(_) | ObjectId::Group(_) | ObjectId::Region(_) => object,
        };
        if !taken.contains(&whole) {
            reach(session, whole, &[]);
            taken.push(whole);
        }
    }
    taken
}

/// Say that `verb` takes groups and `object` is none.
pub(in crate::map::verbs::edit) fn not_a_group(
    session: &mut Session<'_>,
    verb: &str,
    object: ObjectId,
) {
    let around = session.index.view.enclosing_groups(object).next();
    let way = around.map_or(String::new(), |around| {
        let around = session.describe(ObjectId::Group(around));
        format!("; {around} is the group that holds it")
    });
    let problem = format!(
        "{verb} takes groups, and {} is not one{way}",
        session.describe(object)
    );
    session.problems.push(problem);
}

/// Test that the run may take `object` from its container: it sits in no
/// linked copy but itself and those the run dissolves, and in no locked
/// region.
pub(super) fn reach(session: &mut Session<'_>, object: ObjectId, dissolved: &[usize]) {
    if let Some((copy, link)) = copy_around(session, object, dissolved) {
        let blocked = Blocked::InsideInstance {
            object: session.describe(object),
            copy,
            link,
        };
        session.problems.push(blocked.to_string());
        return;
    }
    session.lock(object);
    if let ObjectId::Group(group) = object
        && let Err(reason) = session
            .links
            .touch_instance(session.index.view.document, group)
    {
        session.problems.push(reason);
    }
}

/// The outermost linked copy around `object`, itself and `dissolved`
/// excluded, and its link id. The outermost, since only a copy inside no
/// other goes whole.
fn copy_around(
    session: &Session<'_>,
    object: ObjectId,
    dissolved: &[usize],
) -> Option<(String, String)> {
    let view = &session.index.view;
    let copy = view
        .enclosing_groups(object)
        .filter(|&group| session.links.is_instance(group) && !dissolved.contains(&group))
        .last()?;
    named_copy(session, copy)
}

fn named_copy(session: &Session<'_>, copy: usize) -> Option<(String, String)> {
    let link = session.index.view.groups[copy].link_id.clone()?;
    Some((session.describe(ObjectId::Group(copy)), link))
}

/// The group or layer `--into` names, when `objects` can go there. `None`
/// when the run already refuses.
pub(super) fn target(
    session: &mut Session<'_>,
    typed: &str,
    objects: &[ObjectId],
) -> Result<Option<Container>, Refusal> {
    let Some(into) = add::into(session, typed)? else {
        return Ok(None);
    };
    let Container::Group(group) = into else {
        return Ok(Some(into));
    };
    let named = session.describe(ObjectId::Group(group));
    let around = copy_around(session, ObjectId::Group(group), &[]).or_else(|| {
        let itself = session.links.is_instance(group);
        itself.then(|| named_copy(session, group)).flatten()
    });
    if let Some((copy, link)) = around {
        let blocked = Blocked::IntoInstance {
            target: named,
            copy,
            link,
        };
        session.problems.push(blocked.to_string());
        return Ok(None);
    }
    let mut fits = true;
    for &object in objects {
        let ObjectId::Group(moved) = object else {
            continue;
        };
        if moved == group {
            fits = false;
            session.problems.push(format!(
                "{named} cannot go into itself; name another group or layer after --into"
            ));
        } else if session.index.contains(moved, ObjectId::Group(group)) {
            fits = false;
            let problem = format!(
                "{} holds {named}, so it cannot go into it; name a group or layer outside it \
                 after --into",
                session.describe(object)
            );
            session.problems.push(problem);
        }
    }
    Ok(fits.then_some(into))
}

/// How many groups stand around the things `home` holds.
fn depth(session: &Session<'_>, home: Home) -> usize {
    match home {
        Home::Read(Container::Layer(_)) => 0,
        Home::Read(Container::Group(group)) => 1 + enclosing_count(session, ObjectId::Group(group)),
        Home::Made { parent, .. } => 1 + depth(session, Home::Read(parent)),
    }
}

fn enclosing_count(session: &Session<'_>, object: ObjectId) -> usize {
    session.index.view.enclosing_groups(object).count()
}

/// The entities that go where `object` goes, in file order: its own, and
/// for a group everything inside it.
pub(super) fn entities_of(session: &Session<'_>, object: ObjectId) -> Vec<NodeId> {
    match object {
        ObjectId::Group(group) => group_entities(&session.index, group),
        _ => entity_node(&session.index, object).into_iter().collect(),
    }
}

/// Move each object to its new home, those that share one in the order
/// given. An object inside another that moves goes to its own home.
pub(super) fn carry(session: &mut Session<'_>, moves: &[(ObjectId, Home)]) {
    // Which move takes each entity: the innermost, so the deepest is last.
    let mut deepest_last: Vec<usize> = (0..moves.len()).collect();
    deepest_last.sort_by_key(|&at| enclosing_count(session, moves[at].0));
    let mut mover: HashMap<NodeId, usize> = HashMap::new();
    for at in deepest_last {
        for entity in entities_of(session, moves[at].0) {
            mover.insert(entity, at);
        }
    }

    // Outer homes first: what an outer one gains stands after everything an
    // inner one gains, even where both follow the same entity.
    let mut homes: Vec<Home> = Vec::new();
    for &(_, home) in moves {
        if !homes.contains(&home) {
            homes.push(home);
        }
    }
    homes.sort_by_key(|&home| depth(session, home));
    for home in homes {
        let after = match home {
            Home::Made { entity, .. } => Some(entity),
            Home::Read(container) => last_child(&session.index, container, |id| {
                !mover
                    .get(&id)
                    .is_some_and(|&at| holds(session, container, moves[at].0))
            }),
        };
        let mut entities = Vec::new();
        for (at, &(object, _)) in moves.iter().enumerate().filter(|(_, held)| held.1 == home) {
            let own = entities_of(session, object)
                .into_iter()
                .filter(|id| mover[id] == at);
            entities.extend(own);
        }
        session.run.move_entities(&entities, after);
        for &(object, _) in moves.iter().filter(|held| held.1 == home) {
            if let Err(reason) = settle(session, object, home) {
                session.problems.push(reason);
                return;
            }
        }
    }
}

/// Whether `object` sits in `container`, at any depth.
fn holds(session: &Session<'_>, container: Container, object: ObjectId) -> bool {
    match container {
        Container::Group(group) => session.index.contains(group, object),
        Container::Layer(layer) => session.index.layer_of(object) == Some(layer),
    }
}

/// Make `object` a child of `home`: a brush goes into its entity, an entity
/// names it in the one key TrenchBroom writes for it.
fn settle(session: &mut Session<'_>, object: ObjectId, home: Home) -> Result<(), String> {
    let view = &session.index.view;
    let document = view.document;
    if let ObjectId::Brush(brush) = object {
        let holder = match home {
            Home::Made { entity, .. } => entity,
            Home::Read(container) => {
                let source = match container {
                    Container::Group(group) => Some(view.groups[group].source),
                    Container::Layer(layer) => view.layers[layer].source.or(view.worldspawn),
                };
                document.entities[source.ok_or("the map has no worldspawn to hold a brush")?].id
            }
        };
        let (entity, held) = view.brushes[brush].source;
        return session
            .run
            .move_brush(document.entities[entity].brushes[held].id, holder);
    }
    let source = match object {
        ObjectId::Group(group) => view.groups[group].source,
        ObjectId::Entity(entity) => view.entities[entity].source,
        _ => return Ok(()),
    };
    let named = match home {
        Home::Made { id, .. } => Some((GROUP_KEY, id)),
        Home::Read(Container::Group(group)) => Some((GROUP_KEY, view.groups[group].id)),
        Home::Read(Container::Layer(layer)) => view.layers[layer].id.map(|id| (LAYER_KEY, id)),
    };
    let id = document.entities[source].id;
    session.run.unset_key(id, GROUP_KEY)?;
    session.run.unset_key(id, LAYER_KEY)?;
    if let Some((key, value)) = named {
        session.run.set_key(id, key, &value.to_string())?;
    }
    Ok(())
}

/// Remove each group that `moves` left with nothing in it, and then each
/// group around it that held nothing else, as TrenchBroom does.
pub(super) fn remove_emptied(session: &mut Session<'_>, moves: &[(ObjectId, Home)]) {
    let view = &session.index.view;
    let homes: HashMap<ObjectId, Home> = moves.iter().copied().collect();
    // The container each object is in once `moves` is done, as read; `None`
    // for one in a group this run made.
    let now = |object: ObjectId| match homes.get(&object) {
        Some(Home::Made { .. }) => None,
        Some(&Home::Read(container)) => Some(container),
        None => view.container_of(object),
    };
    let mut held = vec![0usize; view.groups.len()];
    let mut count = |container: Option<Container>| {
        if let Some(Container::Group(group)) = container {
            held[group] += 1;
        }
    };
    (0..view.entities.len()).for_each(|entity| count(now(ObjectId::Entity(entity))));
    (0..view.groups.len()).for_each(|group| count(now(ObjectId::Group(group))));
    (0..view.brushes.len())
        .filter(|&brush| view.brushes[brush].owner == Owner::World)
        .for_each(|brush| count(now(ObjectId::Brush(brush))));
    if let Some(&(_, Home::Made { parent, .. })) = moves.first() {
        count(Some(parent));
    }
    let mut left: Vec<Container> = moves
        .iter()
        .filter_map(|&(object, _)| view.container_of(object))
        .collect();
    let mut emptied = Vec::new();
    while let Some(container) = left.pop() {
        let Container::Group(group) = container else {
            continue;
        };
        if held[group] > 0 || emptied.contains(&group) {
            continue;
        }
        emptied.push(group);
        if let Some(around) = now(ObjectId::Group(group)) {
            if let Container::Group(around) = around {
                held[around] -= 1;
            }
            left.push(around);
        }
    }
    for group in emptied {
        let object = ObjectId::Group(group);
        let named = session.describe(object);
        session.notes.notes.push(format!(
            "{named} held nothing else and was removed, as TrenchBroom removes a group left empty"
        ));
        let id = entity_node_of_group(session, group);
        if let Err(reason) = session.run.remove_entity(id) {
            session.problems.push(reason);
        }
    }
}

/// The entity that stands for `group`.
pub(super) fn entity_node_of_group(session: &Session<'_>, group: usize) -> NodeId {
    let view = &session.index.view;
    view.document.entities[view.groups[group].source].id
}
