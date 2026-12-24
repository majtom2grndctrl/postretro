//! `unlink`: each selected copy takes a link id of its own, and so does each
//! link inside it that reaches past it. Inside a linked copy the same lands
//! in every copy, so the group follows the one around it and nothing else.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{HashMap, HashSet};

use super::super::group_ids::GroupIds;
use super::super::{Seams, Session, open, path_and_rest};
use super::cut::{Table, part, with_inner};
use crate::map::output::Output;
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::view::ObjectId;

pub(in crate::map::verbs::edit) fn unlink(
    args: &Args,
    seams: &Seams<'_>,
) -> Result<Output, Refusal> {
    let (path, terms) = path_and_rest(args, "unlink")?;
    if terms.is_empty() {
        return Err(usage("unlink needs a selection of groups"));
    }
    let opening = open(&path)?;
    let mut session = Session::new(&opening, args);
    let selected = session.select(&terms, args.all)?;
    let mut table = Table::of(&session.index.view);
    let read = Table::of(&session.index.view);
    let mut ids = GroupIds::of(&session.run.doc, &opening.opened.text);
    // Groups an earlier selected copy's unlinking reached already.
    let mut done: HashSet<usize> = HashSet::new();
    for object in selected {
        let ObjectId::Group(group) = object else {
            not_a_group(&mut session, object);
            continue;
        };
        if done.contains(&group) {
            continue;
        }
        // By the ids as read: the last copy of a link whose others this run
        // parted is still one to part.
        if read.holders(group).len() < 2 {
            stands_alone(&mut session, &table, group);
        } else if table.links().contains(table.id(group).unwrap_or_default())
            || table.holders(group).len() < 2
        {
            match targets(&session, &table, group) {
                Ok(targets) => {
                    part(&mut session, &mut table, &mut ids, group, &targets);
                    done.extend(targets.iter().map(|target| target[0]));
                }
                Err(reason) => session.problems.push(reason),
            }
        } else {
            follows(&mut session, &table, group);
        }
    }
    table.write(&mut session, &read);
    session.finish(seams)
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

fn not_a_group(session: &mut Session<'_>, object: ObjectId) {
    let around = session.index.view.enclosing_groups(object).next();
    let way = around.map_or(String::new(), |around| {
        let around = session.describe(ObjectId::Group(around));
        format!("; {around} is the group that holds it")
    });
    let problem = format!(
        "unlink takes groups, and {} is not one{way}",
        session.describe(object)
    );
    session.problems.push(problem);
}

/// Say why a group no other shares a link with is left as it is.
fn stands_alone(session: &mut Session<'_>, table: &Table, group: usize) {
    if table.copy_around(&session.index.view, group).is_some() {
        return follows(session, table, group);
    }
    let named = session.describe(ObjectId::Group(group));
    session.notes.notes.push(format!(
        "{named} shares its link with no other group; there is nothing to unlink"
    ));
}

/// Say that a group follows the linked group around it and nothing else.
fn follows(session: &mut Session<'_>, table: &Table, group: usize) {
    let Some(around) = table.copy_around(&session.index.view, group) else {
        return;
    };
    let (named, around) = (
        session.describe(ObjectId::Group(group)),
        session.describe(ObjectId::Group(around)),
    );
    session.notes.notes.push(format!(
        "{named} was left as it is: it only follows linked group {around} around it, which is \
         the one to unlink"
    ));
}
