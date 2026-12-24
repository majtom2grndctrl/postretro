//! `unlink`: each selected copy takes a link id of its own, and so does each
//! link inside it that reaches past it. Inside a linked copy the same lands
//! in every copy, so the group follows the one around it and nothing else.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{HashMap, HashSet};

use super::super::group_ids::GroupIds;
use super::super::{Map, Session};
use super::carry::not_a_group;
use super::cut::{Table, part, with_inner};
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::view::ObjectId;

pub(in crate::map::verbs::edit) fn unlink<'a>(
    args: &Args,
    map: &'a Map,
) -> Result<Session<'a>, Refusal> {
    let terms = args.positionals.clone();
    if terms.is_empty() {
        return Err(usage("unlink needs a selection of groups"));
    }
    let opening = map.open()?;
    let mut session = Session::new(opening, args);
    let selected = session.select(&terms, args.all)?;
    let mut table = Table::of(&session.index.view);
    let read = Table::of(&session.index.view);
    let mut ids = GroupIds::of(&session.run.doc, opening.document().source());
    // Groups an earlier selected copy's unlinking reached already.
    let mut done: HashSet<usize> = HashSet::new();
    let mut left: Vec<usize> = Vec::new();
    for object in selected {
        let ObjectId::Group(group) = object else {
            not_a_group(&mut session, "unlink", object);
            continue;
        };
        if done.contains(&group) {
            continue;
        }
        // By the ids as read: the last copy of a link whose others this run
        // parted is still one to part.
        let own = read.holders(group).len() > 1
            && (table.holders(group).len() < 2
                || table.id(group).is_some_and(|id| table.links().contains(id)));
        match targets(&session, &table, group) {
            Ok(targets) => {
                if part(
                    &mut session,
                    &mut table,
                    &mut ids,
                    group,
                    own,
                    &targets,
                    &[],
                ) {
                    done.extend(targets.iter().map(|target| target[0]));
                } else {
                    left.push(group);
                }
            }
            Err(reason) if own => session.problems.push(reason),
            Err(_) => left.push(group),
        }
    }
    // One a later group's unlinking reached was not left.
    left.retain(|&group| table.id(group) == read.id(group));
    for group in left {
        left_alone(&mut session, &table, group);
    }
    table.write(&mut session, &read);
    Ok(session)
}

/// `group` and the groups inside it, in file order after itself, then the
/// same groups in every other copy of the linked group around it.
fn targets(session: &Session<'_>, table: &Table, group: usize) -> Result<Vec<Vec<usize>>, String> {
    let view = &session.index.view;
    let held = with_inner(session, group);
    let Some(around) = table.copy_around(view, group) else {
        return Ok(vec![held]);
    };
    let sources: Vec<usize> = held
        .iter()
        .map(|&inner| view.groups[inner].source)
        .collect();
    let groups: HashMap<usize, usize> = view
        .groups
        .iter()
        .enumerate()
        .map(|(index, group)| (group.source, index))
        .collect();
    let copies = session
        .links
        .in_each_copy(view.document, around, &sources)?;
    let mut targets = vec![held];
    for (copy, sources) in copies {
        // One the run parted already follows nothing here.
        if copy != around && table.id(copy) == table.id(around) {
            targets.push(
                sources
                    .iter()
                    .map(|source| groups[source])
                    .collect::<Vec<usize>>(),
            );
        }
    }
    Ok(targets)
}

/// Say why a group that follows nothing `unlink` could cut is left as it is.
fn left_alone(session: &mut Session<'_>, table: &Table, group: usize) {
    let named = session.describe(ObjectId::Group(group));
    let note = match table.copy_around(&session.index.view, group) {
        Some(around) => format!(
            "{named} was left as it is: it only follows linked group {} around it, which is the \
             one to unlink",
            session.describe(ObjectId::Group(around))
        ),
        None => format!("{named} shares its link with no other group; there is nothing to unlink"),
    };
    session.notes.notes.push(note);
}
