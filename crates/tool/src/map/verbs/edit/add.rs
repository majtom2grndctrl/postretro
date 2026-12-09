//! `add`: a point entity at an origin, or a brush entity around brushes the
//! map already holds, which leave their owner with their bytes intact. The
//! new entity goes into the default layer, or `--into` a group or layer,
//! after that container's last child.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::fmt::Write as _;

use glam::DVec3;

use super::linked::carried_origin;
use super::set::{assignment, owned, unwritable};
use super::{Opening, Seams, Session, open, path_and_rest};
use crate::map::document::{Brush, NodeId};
use crate::map::edit::facing;
use crate::map::fgd::{self, ClassKind, ValueCheck};
use crate::map::index::Index;
use crate::map::output::{Failure, Output};
use crate::map::style;
use crate::map::verbs::args::Args;
use crate::map::verbs::{Refusal, usage};
use crate::map::view::{Container, ObjectId};

pub(super) fn add(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let (path, mut rest) = path_and_rest(args, "add")?;
    if rest.is_empty() {
        return Err(usage("add needs a class"));
    }
    let classname = rest.remove(0);
    if classname.contains(['=', '"', ' ']) || classname.is_empty() {
        return Err(usage(format!("`{classname}` is not a class name")));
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
        if unwritable(&parsed.value) {
            return Err(usage(format!(
                "`{word}`: a key value cannot hold a double quote or a line break"
            )));
        }
        properties.retain(|(key, _)| *key != parsed.key);
        properties.push((parsed.key, parsed.value));
    }
    let origin = match args.value("--origin") {
        Some(text) => {
            Some(vector(text).ok_or_else(|| usage(format!("--origin takes x,y,z, not `{text}`")))?)
        }
        None => None,
    };
    let opening = open(&path)?;
    run(
        &opening, args, seams, &classname, properties, origin, &terms,
    )
}

/// `x,y,z` or `x y z`.
fn vector(text: &str) -> Option<DVec3> {
    let numbers: Vec<f64> = text
        .split([',', ' '])
        .filter(|part| !part.is_empty())
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    let [x, y, z] = numbers[..] else {
        return None;
    };
    Some(DVec3::new(x, y, z))
}

fn run(
    opening: &Opening,
    args: &Args,
    seams: &Seams<'_>,
    classname: &str,
    keys: Vec<(String, String)>,
    origin: Option<DVec3>,
    terms: &[String],
) -> Result<Output, Refusal> {
    let mut session = Session::new(opening, args);
    let brushes = if terms.is_empty() {
        Vec::new()
    } else {
        session.select(terms, args.all)?
    };
    let class = fgd::engine().class(classname);
    let new = format!("the new {classname}");

    // Shape: a point class takes an origin, a brush class brushes.
    let solid = match class.map(|class| class.kind) {
        Some(ClassKind::Point) => false,
        Some(ClassKind::Solid) => true,
        None => {
            session.notes.warnings.push(format!(
                "warning: class `{classname}` is not in the engine FGD; its keys are not checked"
            ));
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
            let mut problem = format!("{new}: `{classname}` declares no key `{key}`");
            let close = fgd::close_keys(class, key);
            if !close.is_empty() {
                let quoted: Vec<String> = close.iter().map(|name| format!("`{name}`")).collect();
                let _ = write!(problem, "; did you mean {}?", quoted.join(", "));
            }
            problem.push_str("; pass --undeclared to write it anyway");
            session.problems.push(problem);
            continue;
        }
        if let Some(decl) = decl {
            match fgd::check_value(decl, value) {
                ValueCheck::Fine => {}
                ValueCheck::Warn(message) => session
                    .notes
                    .warnings
                    .push(format!("warning: {new}: {message}; written anyway")),
                ValueCheck::Refuse(message) => session
                    .problems
                    .push(format!("{new}: `{key}` cannot be {value:?}: {message}")),
            }
        }
    }

    // Where it goes.
    let into = match args.value("--into") {
        Some(typed) => into(&session, typed)?,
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
        into,
        &properties,
        origin,
        &taken,
        &mut targets,
    );
    if !session.problems.is_empty() {
        return session.finish(seams);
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
        let after = last_child(&session.index, target.into);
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
            entity.push_brush(brush);
        }
        let position = match after {
            Some(id) => session
                .run
                .doc
                .entity_position(id)
                .map_or(usize::MAX, |at| at + 1),
            None => usize::MAX,
        };
        session.run.insert_entity(position, entity);
    }
    session.finish(seams)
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
            session.problems.push(format!(
                "{new} would be in {hit}; pass --force-lock only when the author asks for it"
            ));
        }
    }
}

/// An add into a group inside a linked instance lands in every instance:
/// the copy's origin and facing carried by that instance's motion, its
/// brushes the same children of that instance. Brushes of an instance go
/// only into a group of that same instance.
fn mirror(
    session: &mut Session<'_>,
    into: Container,
    properties: &[(String, String)],
    origin: Option<DVec3>,
    taken: &[(usize, usize)],
    targets: &mut Vec<Target>,
) {
    let classname = &properties[0].1;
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
            let link = &session.links.links[brush.link].id;
            let object = session.brush_object(entity, held);
            let problem = format!(
                "{} sits in linked group `link:{link}`; its brushes go only --into a group of the \
                 same instance, so every instance can take its own",
                session.describe(object)
            );
            session.problems.push(problem);
            return;
        }
        if place.is_none()
            && let Some(group) = into_place
        {
            let link = &session.links.links[group.link].id;
            let object = session.brush_object(entity, held);
            let problem = format!(
                "{} sits outside linked group `link:{link}`, so the other instances have no \
                 copy of it to take; add it in TrenchBroom",
                session.describe(object)
            );
            session.problems.push(problem);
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
            "the new {classname}'s copy in {}",
            session.describe(ObjectId::Group(group))
        );
        let mut copy = properties.to_vec();
        if let Some(origin) = origin {
            let Some(carried) = carried_origin(&counterpart.motion, classname, origin) else {
                session.problems.push(format!(
                    "{new}: class `{classname}` is not in the engine FGD, so where TrenchBroom \
                     puts it in a turned instance of `link:{link}` is unknown"
                ));
                continue;
            };
            if let Some(held) = copy.iter_mut().find(|(name, _)| name == "origin") {
                held.1 = style::origin_value(carried);
            }
            place_point(session, &new, carried);
        }
        match facing::turned(classname, &copy, counterpart.motion.linear) {
            Ok(None) => {}
            Ok(Some((key, value))) => match copy.iter_mut().find(|(name, _)| *name == key) {
                Some(held) => held.1 = value,
                None => copy.push((key, value)),
            },
            Err(reason) => {
                session
                    .problems
                    .push(format!("{new}: in `link:{link}`: {reason}"));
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

/// The group or layer `--into` names: exactly one.
fn into(session: &Session<'_>, typed: &str) -> Result<Container, Refusal> {
    let objects = session.select(&[typed.to_string()], false)?;
    match objects[0] {
        ObjectId::Group(group) => Ok(Container::Group(group)),
        ObjectId::Layer(layer) => Ok(Container::Layer(layer)),
        other => Err(Refusal::failure(
            Some(session.opening.input.typed.clone()),
            Failure::Refused(format!(
                "--into takes a group or a layer; {} is neither",
                session.describe(other)
            )),
        )),
    }
}

/// The entity a new child of `container` follows: its last child at any
/// depth in file order, or the container itself. `None` puts it last.
fn last_child(index: &Index<'_>, container: Container) -> Option<NodeId> {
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
    positions
        .into_iter()
        .max()
        .map(|position| view.document.entities[position].id)
}
