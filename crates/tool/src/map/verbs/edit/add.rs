//! `add`: a point entity at an origin, or a brush entity around brushes the
//! map already holds, which leave their owner with their bytes intact. The
//! new entity goes into the default layer, or `--into` a group or layer,
//! after that container's last child.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::fmt::Write as _;

use glam::DVec3;

use super::set::{assignment, owned, unwritable};
use super::{Opening, Seams, Session, open, path_and_rest};
use crate::map::document::{Brush, NodeId};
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

    // Where it goes, and the key that says so.
    let into = match args.value("--into") {
        Some(typed) => match into(&session, typed) {
            Ok(container) => container,
            Err(refusal) => return Err(refusal),
        },
        None => Container::Layer(0),
    };
    let mut properties = vec![("classname".to_string(), classname.to_string())];
    if let Some(origin) = origin {
        properties.push(("origin".to_string(), style::origin_value(origin)));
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
    properties.extend(keys);
    match into {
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
    let after = last_child(&session.index, into);

    // The brushes it takes, each from its owner as read.
    let mut taken: Vec<NodeId> = Vec::new();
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
        let view = &session.index.view;
        let (entity, held) = view.brushes[brush].source;
        taken.push(view.document.entities[entity].brushes[held].id);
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
    if !session.problems.is_empty() {
        return session.finish(seams);
    }

    let mut entity = session.run.doc.new_entity(properties);
    let moved: Vec<Brush> = taken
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
    session.finish(seams)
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
