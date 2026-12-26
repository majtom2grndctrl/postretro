//! `put`: move objects, keys and geometry unchanged, into another group or
//! layer.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::super::{Map, Session};
use super::carry::{Home, carry, gather, remove_emptied, target};
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::view::{Container, ObjectId};

pub(in crate::map::verbs::edit) fn put<'a>(
    args: &Args,
    map: &'a Map,
) -> Result<Session<'a>, Refusal> {
    let terms = args.positionals.clone();
    if terms.is_empty() {
        return Err(usage("put needs a selection"));
    }
    let Some(typed) = args.value("--into") else {
        return Err(usage("put needs --into <group or layer>"));
    };
    let opening = map.open()?;
    let mut session = Session::new(opening, args);
    let selected = session.select(&terms, args.all)?;
    let mut objects = gather(&mut session, "put", &selected);
    let into = target(&mut session, typed, &objects)?;
    let Some(into) = into.filter(|_| session.problems.is_empty()) else {
        return Ok(session);
    };
    let there = |object: ObjectId| session.index.view.container_of(object) == Some(into);
    let (stay, go): (Vec<_>, Vec<_>) = objects.drain(..).partition(|&object| there(object));
    let container = session.describe(match into {
        Container::Group(group) => ObjectId::Group(group),
        Container::Layer(layer) => ObjectId::Layer(layer),
    });
    for object in stay {
        let note = format!(
            "{} is in {container} already and was left as it is",
            session.describe(object)
        );
        session.notes.notes.push(note);
    }
    let moves: Vec<(ObjectId, Home)> = go
        .into_iter()
        .map(|object| (object, Home::Read(into)))
        .collect();
    carry(&mut session, &moves);
    remove_emptied(&mut session, &moves);
    Ok(session)
}
