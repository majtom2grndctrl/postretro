//! `put`: move objects, keys and geometry unchanged, into another group or
//! layer.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::super::{Seams, Session, open, path_and_rest};
use super::carry::{Home, carry, gather, remove_emptied, target};
use crate::map::output::Output;
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::view::{Container, ObjectId};

pub(in crate::map::verbs::edit) fn put(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let (path, terms) = path_and_rest(args, "put")?;
    if terms.is_empty() {
        return Err(usage("put needs a selection"));
    }
    let Some(typed) = args.value("--into") else {
        return Err(usage("put needs --into <group or layer>"));
    };
    let opening = open(&path)?;
    let mut session = Session::new(&opening, args);
    let selected = session.select(&terms, args.all)?;
    let mut objects = gather(&mut session, "put", &selected);
    let into = target(&mut session, typed, &objects)?;
    let Some(into) = into.filter(|_| session.problems.is_empty()) else {
        return session.finish(seams);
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
    session.finish(seams)
}
