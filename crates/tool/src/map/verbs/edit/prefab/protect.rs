//! `protect` and `unprotect`: mark a key as each linked copy's own, and give
//! it back to the link. In a prefab a protected key is a parameter.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::super::linked_keys::in_frame;
use super::super::set::{suggest, unwritable};
use super::super::{Map, Session, entity_node};
use crate::map::blocked::Blocked;
use crate::map::document::{Entity, NodeId};
use crate::map::fgd::{Class, ClassUse};
use crate::map::index::Index;
use crate::map::prefab::{LABEL, instances, label_wanted, prefab_of_file};
use crate::map::protected::{self, PROTECTED};
use crate::map::select::suggest::close_matches;
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::view::ObjectId;

pub(in crate::map::verbs::edit) fn protect<'a>(
    args: &Args,
    map: &'a Map,
) -> Result<Session<'a>, Refusal> {
    let (mut session, entities, key) = selected("protect", args, map)?;
    if let Some(reason) = unprotectable(&key) {
        let problem = format!("cannot protect `{key}`: {reason}");
        session.problems.push(problem);
        return Ok(session);
    }
    for (object, at) in entities {
        let named = session.describe(object);
        let document = &session.opening.input.maps[0].document;
        let entity = &document.entities[session.index.view.entities[at].source];
        let file = session.opening.input.typed.as_str();
        let scope = label_scope(&session.index, file, at);
        if let Some(wanted) = label_wanted(&session.index, file, at, &[&key], &scope) {
            session.problems.push(wanted.message);
            continue;
        }
        let class_use = session.opening.definitions.of_entity(entity);
        if let Some(class) = class_use.found
            && undeclared(&class_use, entity, &key)
            && !args.switch("--undeclared")
        {
            let mut problem = format!(
                "{named} has no key `{key}`, and `{}` declares none{}",
                entity.classname(),
                class_use.unread()
            );
            suggest(&mut problem, &class.close_keys(&key));
            problem.push_str("; pass --undeclared to protect it anyway");
            session.problems.push(problem);
            continue;
        }
        let mut keys = protected::keys(held(&session, entity.id));
        if keys.contains(&key) {
            let note = format!("{named} protects `{key}` already");
            session.notes.notes.push(note);
            continue;
        }
        keys.push(key.clone());
        write(&mut session, entity.id, &keys);
    }
    Ok(session)
}

pub(in crate::map::verbs::edit) fn unprotect<'a>(
    args: &Args,
    map: &'a Map,
) -> Result<Session<'a>, Refusal> {
    let (mut session, entities, key) = selected("unprotect", args, map)?;
    for (object, at) in entities {
        let named = session.describe(object);
        let source = session.index.view.entities[at].source;
        let id = session.opening.document().entities[source].id;
        let mut keys = protected::keys(held(&session, id));
        if !keys.contains(&key) {
            let mut problem = format!("{named} does not protect `{key}`");
            if keys.is_empty() {
                problem.push_str("; it protects no key");
            } else {
                suggest(
                    &mut problem,
                    &close_matches(&key, keys.iter().map(String::as_str)),
                );
            }
            session.problems.push(problem);
            continue;
        }
        keys.retain(|held| *held != key);
        write(&mut session, id, &keys);
        if let Err(problem) = take_back(&mut session, source, &named, &key) {
            session.problems.push(problem);
        }
    }
    Ok(session)
}

/// An entity a term selected, with its place among the view's.
type Selected = (ObjectId, usize);

/// The run's session, the entities its terms select, and the key its last
/// word names.
fn selected<'a>(
    verb: &str,
    args: &Args,
    map: &'a Map,
) -> Result<(Session<'a>, Vec<Selected>, String), Refusal> {
    let mut terms = args.positionals.clone();
    let key = terms
        .pop()
        .filter(|key| !key.is_empty() && !terms.is_empty());
    let Some(key) = key else {
        return Err(usage(format!("{verb} needs a selection and a key")));
    };
    if let Some(reason) = unwritable(&key) {
        return Err(usage(format!("`{key}`: {reason}")));
    }
    let mut session = Session::new(map.open()?, args);
    let mut entities = Vec::new();
    for object in session.select(&terms, args.all)? {
        if let ObjectId::Entity(at) = object {
            session.lock(object);
            entities.push((object, at));
            continue;
        }
        let named = session.describe(object);
        let problem = if entity_node(&session.index, object).is_some() {
            format!("{named} holds no parameter; only an entity's own keys can be protected")
        } else {
            format!("{named} is not an entity; keys belong to entities")
        };
        session.problems.push(problem);
    }
    Ok((session, entities, key))
}

/// Whether `protect` takes `key` on `entity` only with `--undeclared`: its
/// class declares no such key, and it holds none.
pub(super) fn undeclared(class: &ClassUse<'_>, entity: &Entity, key: &str) -> bool {
    let known = |class: &Class| class.key(key).is_some();
    class.found.is_some_and(|class| !known(class)) && entity.property(key).is_none()
}

/// Why no copy may keep a value of its own for `key`.
pub(super) fn unprotectable(key: &str) -> Option<&'static str> {
    match key {
        "classname" => Some("an entity's class is not a key"),
        "origin" => Some("where an entity stands follows its group"),
        "locked" => Some("`locked` is the author's alone"),
        LABEL => Some("`place` and `update-prefabs` find the entity by it"),
        _ if key.starts_with("_tb_") => Some("`_tb_*` keys are TrenchBroom's"),
        _ => None,
    }
}

/// The entities among which entity `at` of the map `file` needs a label of
/// its own: those of the prefab the file is, those of the prefab instance
/// around it, or those of the outermost group, which `extract` may take.
pub(super) fn label_scope(index: &Index<'_>, file: &str, at: usize) -> Vec<usize> {
    let every = 0..index.view.entities.len();
    if prefab_of_file(file.as_ref()).is_some() {
        return every.collect();
    }
    let instances = instances(&index.view);
    let around = |at: usize| {
        let groups = index.view.enclosing_groups(ObjectId::Entity(at));
        let groups: Vec<usize> = groups.collect();
        let instance = groups.iter().find(|group| instances.contains(group));
        instance.or(groups.last()).copied()
    };
    match around(at) {
        None => vec![at],
        own => every.filter(|&other| around(other) == own).collect(),
    }
}

/// Entity `id` as the run so far left it.
fn held<'s>(session: &'s Session<'_>, id: NodeId) -> &'s Entity {
    session.run.entity(id).expect("the run removes no entity")
}

fn write(session: &mut Session<'_>, id: NodeId, keys: &[String]) {
    let done = if keys.is_empty() {
        session.run.unset_key(id, PROTECTED)
    } else {
        session
            .run
            .set_key(id, PROTECTED, &protected::written(keys))
    };
    if let Err(reason) = done {
        session.problems.push(reason);
    }
}

/// Give document entity `source` the value of `key` a linked copy of it holds
/// unprotected, as TrenchBroom does. Where none does, the value stays.
fn take_back(
    session: &mut Session<'_>,
    source: usize,
    named: &str,
    key: &str,
) -> Result<(), String> {
    let document = session.opening.document();
    let Some(place) = session.links.place(source) else {
        return Ok(());
    };
    let Some((copy, entity)) = session
        .links
        .counterparts(document, place)?
        .into_iter()
        .map(|copy| (copy, held(session, document.entities[copy.entity].id)))
        .find(|(_, entity)| {
            entity.property(key).is_some()
                && !protected::keys(entity).iter().any(|held| held == key)
        })
    else {
        return Ok(());
    };
    let id = document.entities[source].id;
    let class = session.opening.definitions.of_entity(entity);
    let back = copy.motion.rotation.transpose();
    let value = in_frame(&class, &entity.properties, key, back).map_err(|reason| {
        let other = super::super::linked::Place {
            instance: copy.instance,
            ..place
        };
        Blocked::UnknownFacing {
            object: named.to_string(),
            link: session.links.links[place.link].id.clone(),
            reason,
            copy: session.links.name(other).to_string(),
        }
        .to_string()
    })?;
    let value = value.expect("the copy holds the key");
    let had = held(session, id).property(key).map(str::to_string);
    if had.as_deref() == Some(value.as_str()) {
        return Ok(());
    }
    let from = session
        .object_of(copy.entity)
        .map(|object| session.describe(object));
    session.run.set_key(id, key, &value)?;
    session.notes.notes.push(format!(
        "{named}: `{key}` was {}; it now holds {value}, which its linked copy {} does",
        had.as_deref().unwrap_or("absent"),
        from.unwrap_or_default()
    ));
    Ok(())
}
