//! `add`: a point entity at an origin, or a brush entity around brushes the
//! map already holds, which leave their owner with their bytes intact. The
//! new entity goes into the default layer, or `--into` a group or layer,
//! after that container's last child.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::DVec3;

use super::linked::Place;
use super::session::inside_lock;
use super::set::{assignment, owned, suggest, unwritable};
use super::{Map, Opening, Session};
use crate::map::blocked::Blocked;
use crate::map::document::{Brush, NodeId};
use crate::map::edit::facing::{self, carried_origin};
use crate::map::edit::ops::typed_vector;
use crate::map::fgd::{ClassKind, ClassUse, ValueCheck, check_value};
use crate::map::index::Index;
use crate::map::output::Failure;
use crate::map::style;
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::view::{Container, ObjectId};

pub(super) fn add<'a>(args: &Args, map: &'a Map) -> Result<Session<'a>, Refusal> {
    let mut rest = args.positionals.clone();
    if rest.is_empty() {
        return Err(usage("add needs a class"));
    }
    let classname = rest.remove(0);
    if classname.contains(['=', ' ']) || classname.is_empty() {
        return Err(usage(format!("`{classname}` is not a class name")));
    }
    // The class name is the `classname` key's value, written as any other.
    if let Some(reason) = unwritable(&classname) {
        return Err(usage(format!(
            "`{classname}` is not a class name: {reason}"
        )));
    }
    let (keys, terms): (Vec<String>, Vec<String>) = rest
        .into_iter()
        .partition(|word| assignment(word).is_some());
    let mut properties: Vec<(String, String)> = Vec::new();
    for word in &keys {
        let parsed = assignment(word).expect("partitioned");
        if !parsed.is_absolute() {
            return Err(usage(format!(
                "add takes key=value; `{word}` changes a value the new entity does not have"
            )));
        }
        if let Some(reason) = owned(&parsed.key) {
            return Err(Refusal::failure(
                None,
                Failure::Refused(format!("cannot set `{}`: {reason}", parsed.key)),
            ));
        }
        if let Some(reason) = unwritable(&parsed.value) {
            return Err(usage(format!("`{word}`: {reason}")));
        }
        properties.retain(|(key, _)| *key != parsed.key);
        properties.push((parsed.key, parsed.value));
    }
    let origin = match args.value("--origin") {
        Some(text) => {
            Some(typed_vector(text).map_err(|reason| usage(format!("--origin: {reason}")))?)
        }
        None => None,
    };
    let opening = map.open()?;
    run(opening, args, &classname, properties, origin, &terms)
}

fn run<'a>(
    opening: &'a Opening,
    args: &Args,
    classname: &str,
    keys: Vec<(String, String)>,
    origin: Option<DVec3>,
    terms: &[String],
) -> Result<Session<'a>, Refusal> {
    let mut session = Session::new(opening, args);
    let brushes = if terms.is_empty() {
        Vec::new()
    } else {
        session.select(terms, args.all)?
    };
    let kind = match origin {
        Some(_) => ClassKind::Point,
        None => ClassKind::Solid,
    };
    let class_use = opening.definitions.class(classname, kind);
    let class = class_use.found;
    let new = format!("the new {classname}");

    // Shape: a point class takes an origin, a brush class brushes.
    let solid = match class.map(|class| class.kind) {
        Some(ClassKind::Point) => false,
        Some(ClassKind::Solid) => true,
        None => {
            let mut warning = format!(
                "warning: {}; its keys are not checked",
                class_use.undeclared()
            );
            suggest(&mut warning, &opening.definitions.close_classes(classname));
            session.notes.warnings.push(warning);
            origin.is_none()
        }
    };
    match (solid, origin.is_some(), brushes.is_empty()) {
        (false, _, false) => session.problems.push(format!(
            "{classname} is a point class; it takes --origin, not brushes"
        )),
        (false, false, true) => session.problems.push(format!(
            "{classname} is a point class; give it --origin x,y,z"
        )),
        (true, true, _) => session.problems.push(format!(
            "{classname} is a brush class; it takes brushes, not --origin"
        )),
        (true, false, true) => session.problems.push(format!(
            "{classname} is a brush class; name the brushes it takes"
        )),
        _ => {}
    }

    // Keys, checked against the FGD as `set` checks them.
    let undeclared = args.switch("--undeclared");
    for (key, value) in &keys {
        let decl = class.and_then(|class| class.key(key));
        if let Some(class) = class
            && decl.is_none()
            && !undeclared
        {
            let mut problem = format!(
                "{new}: `{classname}` declares no key `{key}`{}",
                class_use.unread()
            );
            suggest(&mut problem, &class.close_keys(key));
            problem.push_str("; pass --undeclared to write it anyway");
            session.problems.push(problem);
            continue;
        }
        if let Some(decl) = decl {
            match check_value(decl, value) {
                ValueCheck::Fine => {}
                ValueCheck::Warn(message) => session
                    .notes
                    .warnings
                    .push(format!("warning: {new}: {message}; written anyway")),
                ValueCheck::Refuse(message) => session.problems.push(format!(
                    "{new}: `{key}` cannot be {value:?}: {message}{}",
                    class_use.unread()
                )),
            }
        }
    }

    // Where it goes.
    let into = match args.value("--into") {
        Some(typed) => match into(&mut session, typed)? {
            Some(into) => into,
            None => return Ok(session),
        },
        None => Container::Layer(0),
    };
    if let Some(origin) = origin {
        place_point(&mut session, &new, origin);
    }

    // The brushes it takes, each from its owner as read.
    let mut taken: Vec<(usize, usize)> = Vec::new();
    for &object in &brushes {
        let ObjectId::Brush(brush) = object else {
            let problem = format!(
                "{} is not a brush; a brush entity takes brushes",
                session.describe(object)
            );
            session.problems.push(problem);
            continue;
        };
        session.lock(object);
        taken.push(session.index.view.brushes[brush].source);
    }
    let view = &session.index.view;
    for (entity, held) in view.entities.iter().enumerate() {
        if held.is_brush_entity()
            && !held.brushes.is_empty()
            && held
                .brushes
                .clone()
                .all(|brush| brushes.contains(&ObjectId::Brush(brush)))
        {
            let problem = format!(
                "taking every brush of {} leaves it with none",
                session.describe(ObjectId::Entity(entity))
            );
            session.problems.push(problem);
        }
    }

    // The entity as it lands in `into`, then its copy in every other
    // instance when `into` sits in a linked group.
    let mut properties = vec![("classname".to_string(), classname.to_string())];
    if let Some(origin) = origin {
        properties.push(("origin".to_string(), style::origin_value(origin)));
    }
    properties.extend(keys);
    let mut targets = vec![Target {
        into,
        properties: properties.clone(),
        taken: taken.clone(),
    }];
    mirror(
        &mut session,
        &class_use,
        into,
        &properties,
        origin,
        &taken,
        &mut targets,
    );
    if !session.problems.is_empty() {
        return Ok(session);
    }

    for target in targets {
        let mut properties = target.properties;
        match target.into {
            Container::Group(group) => {
                let id = session.index.view.groups[group].id;
                properties.push(("_tb_group".to_string(), id.to_string()));
            }
            Container::Layer(layer) => {
                if let Some(id) = session.index.view.layers[layer].id {
                    properties.push(("_tb_layer".to_string(), id.to_string()));
                }
            }
        }
        let after = last_child(&session.index, target.into, |_| true);
        let ids: Vec<NodeId> = target
            .taken
            .iter()
            .map(|&(entity, held)| session.index.view.document.entities[entity].brushes[held].id)
            .collect();
        let mut entity = session.run.doc.new_entity(properties);
        let moved: Vec<Brush> = ids
            .iter()
            .filter_map(|&id| session.run.take_brush(id))
            .collect();
        for brush in moved {
            entity.edit().push_brush(brush);
        }
        let position = match after {
            Some(id) => session
                .run
                .entity_position(id)
                .map_or(usize::MAX, |at| at + 1),
            None => usize::MAX,
        };
        session.run.insert_entity(position, entity);
    }
    Ok(session)
}

/// One entity to insert: where, its keys but the container's, and the
/// brushes it takes as (document entity, brush) as read.
struct Target {
    into: Container,
    properties: Vec<(String, String)>,
    taken: Vec<(usize, usize)>,
}

/// The lock test on a new point entity's origin.
fn place_point(session: &mut Session<'_>, new: &str, origin: DVec3) {
    for hit in session.locks.point(origin) {
        if session.common.force_lock {
            session
                .notes
                .notes
                .push(format!("{new}: added inside {hit} (--force-lock)"));
        } else {
            session.problems.push(inside_lock(new, "would be in", &hit));
        }
    }
}

/// An add into a group inside a linked instance lands in every instance:
/// the copy's origin and facing carried by that instance's motion, its
/// brushes the same children of that instance. Brushes of an instance go
/// only into a group of that same instance.
fn mirror(
    session: &mut Session<'_>,
    class: &ClassUse<'_>,
    into: Container,
    properties: &[(String, String)],
    origin: Option<DVec3>,
    taken: &[(usize, usize)],
    targets: &mut Vec<Target>,
) {
    let view = &session.index.view;
    let into_place = match into {
        Container::Group(group) => session.links.place(view.groups[group].source),
        Container::Layer(_) => None,
    };
    let mut brush_places = Vec::new();
    for &(entity, held) in taken {
        let place = session.links.place(entity);
        let same_instance = matches!((place, into_place),
            (Some(brush), Some(group)) if brush.link == group.link && brush.instance == group.instance);
        if let Some(brush) = place
            && !same_instance
        {
            let link = session.links.links[brush.link].id.clone();
            let object = session.describe(session.brush_object(entity, held));
            let copy = session.links.name(brush).to_string();
            let blocked = Blocked::LeavesInstance { object, link, copy };
            session.problems.push(blocked.to_string());
            return;
        }
        if place.is_none()
            && let Some(group) = into_place
        {
            let link = session.links.links[group.link].id.clone();
            let object = session.describe(session.brush_object(entity, held));
            let copy = session.links.name(group).to_string();
            let blocked = Blocked::EntersInstance { object, link, copy };
            session.problems.push(blocked.to_string());
            return;
        }
        brush_places.push((place, held));
    }
    let Some(place) = into_place else {
        return;
    };
    let counterparts = match session
        .links
        .counterparts(session.index.view.document, place)
    {
        Ok(counterparts) => counterparts,
        Err(reason) => {
            session.problems.push(reason);
            return;
        }
    };
    let link = session.links.links[place.link].id.clone();
    for counterpart in counterparts {
        let Some(ObjectId::Group(group)) = session.object_of(counterpart.entity) else {
            continue;
        };
        let new = format!(
            "the new {}'s copy in {}",
            class.name,
            session.describe(ObjectId::Group(group))
        );
        let at = Place {
            instance: counterpart.instance,
            ..place
        };
        let instance = session.links.name(at).to_string();
        let mut copy = properties.to_vec();
        if let Some(origin) = origin {
            let Some(carried) = carried_origin(&counterpart.motion, class, origin) else {
                let blocked = Blocked::UnknownPlace {
                    object: new,
                    undeclared: class.undeclared_since(),
                    link: link.clone(),
                    copy: instance,
                };
                session.problems.push(blocked.to_string());
                continue;
            };
            if let Some(held) = copy.iter_mut().find(|(name, _)| name == "origin") {
                held.1 = style::origin_value(carried);
            }
            place_point(session, &new, carried);
        }
        match facing::turned(class, &copy, counterpart.motion.rotation) {
            Ok(None) => {}
            Ok(Some((key, value))) => match copy.iter_mut().find(|(name, _)| *name == key) {
                Some(held) => held.1 = value,
                None => copy.push((key, value)),
            },
            Err(reason) => {
                let blocked = Blocked::UnknownFacing {
                    object: new,
                    link: link.clone(),
                    reason,
                    copy: instance,
                };
                session.problems.push(blocked.to_string());
                continue;
            }
        }
        let mut copy_taken = Vec::new();
        for &(brush_place, held) in &brush_places {
            let brush_place = brush_place.expect("brushes sit in the instance");
            let entity = session.links.links[brush_place.link].instances[counterpart.instance]
                .members[brush_place.position];
            let object = session.brush_object(entity, held);
            session.lock(object);
            copy_taken.push((entity, held));
        }
        targets.push(Target {
            into: Container::Group(group),
            properties: copy,
            taken: copy_taken,
        });
    }
}

/// The group or layer `--into` names: exactly one. A name that matches
/// nothing, several objects, or neither a group nor a layer joins the
/// run's other problems and gives `None`.
pub(super) fn into(session: &mut Session<'_>, typed: &str) -> Result<Option<Container>, Refusal> {
    let Some(object) = session.select_option("--into", typed)? else {
        return Ok(None);
    };
    match object {
        ObjectId::Group(group) => Ok(Some(Container::Group(group))),
        ObjectId::Layer(layer) => Ok(Some(Container::Layer(layer))),
        other => {
            let problem = format!(
                "--into takes a group or a layer; {} is neither",
                session.describe(other)
            );
            session.problems.push(problem);
            Ok(None)
        }
    }
}

/// The entity a new child of `container` follows: its last child at any
/// depth in file order that is `there`, or the container itself. `None` puts
/// it last.
pub(super) fn last_child(
    index: &Index<'_>,
    container: Container,
    there: impl Fn(NodeId) -> bool,
) -> Option<NodeId> {
    let view = &index.view;
    let inside = |object: ObjectId| match container {
        Container::Group(group) => index.contains(group, object),
        Container::Layer(layer) => index.layer_of(object) == Some(layer),
    };
    let mut positions: Vec<usize> = Vec::new();
    match container {
        Container::Group(group) => positions.push(view.groups[group].source),
        Container::Layer(layer) => {
            positions.extend(view.layers[layer].source);
            if layer == 0 {
                positions.extend(view.worldspawn);
            }
        }
    }
    for (entity, held) in view.entities.iter().enumerate() {
        if inside(ObjectId::Entity(entity)) {
            positions.push(held.source);
        }
    }
    for (group, held) in view.groups.iter().enumerate() {
        if inside(ObjectId::Group(group)) {
            positions.push(held.source);
        }
    }
    positions.sort_unstable();
    let ids = positions
        .into_iter()
        .map(|position| view.document.entities[position].id);
    ids.rev().find(|&id| there(id))
}
