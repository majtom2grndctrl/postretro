//! `ungroup`: dissolve groups. What each held goes to the group or layer
//! around it, and its own entity goes.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::super::group_ids::GroupIds;
use super::super::{Seams, Session, open, path_and_rest};
use super::carry::{Home, carry, entity_node_of_group, reach};
use super::cut::{Table, part, with_inner};
use crate::map::output::Output;
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::view::{Container, ObjectId, Owner};

pub(in crate::map::verbs::edit) fn ungroup(
    args: &Args,
    seams: &Seams<'_>,
) -> Result<Output, Refusal> {
    let (path, terms) = path_and_rest(args, "ungroup")?;
    if terms.is_empty() {
        return Err(usage("ungroup needs a selection of groups"));
    }
    let opening = open(&path)?;
    let mut session = Session::new(&opening, args);
    let selected = session.select(&terms, args.all)?;
    let mut groups = Vec::new();
    for object in selected {
        let ObjectId::Group(group) = object else {
            not_a_group(&mut session, object);
            continue;
        };
        reach(&mut session, object);
        groups.push(group);
    }
    if !session.problems.is_empty() {
        return session.finish(seams);
    }
    cut_inner_links(&mut session, &opening.opened.text, &groups);
    let moves: Vec<(ObjectId, Home)> = groups
        .iter()
        .flat_map(|&group| {
            let home = Home::Read(home_of(&session, &groups, group));
            children(&session, group)
                .into_iter()
                .filter(|child| !matches!(child, ObjectId::Group(inner) if groups.contains(inner)))
                .map(move |child| (child, home))
        })
        .collect();
    carry(&mut session, &moves);
    for group in groups {
        let id = entity_node_of_group(&session, group);
        if let Err(reason) = session.run.remove_entity(id) {
            session.problems.push(reason);
        }
    }
    session.finish(seams)
}

/// What `group` held goes to the innermost container around it that this
/// run does not dissolve as well.
fn home_of(session: &Session<'_>, dissolved: &[usize], group: usize) -> Container {
    let groups = &session.index.view.groups;
    let mut home = groups[group].parent;
    while let Container::Group(around) = home
        && dissolved.contains(&around)
    {
        home = groups[around].parent;
    }
    home
}

/// What `group` holds directly: its brushes, then its entities and groups
/// in file order.
fn children(session: &Session<'_>, group: usize) -> Vec<ObjectId> {
    let view = &session.index.view;
    let held = Container::Group(group);
    let brushes = view.brushes.iter().enumerate().filter_map(|(at, brush)| {
        let own = brush.owner == Owner::World && brush.container == held;
        own.then_some(ObjectId::Brush(at))
    });
    let entities = view.entities.iter().enumerate();
    let mut members: Vec<(usize, ObjectId)> = entities
        .filter(|(_, entity)| entity.container == held)
        .map(|(at, entity)| (entity.source, ObjectId::Entity(at)))
        .chain(
            view.groups[group]
                .children
                .iter()
                .map(|&inner| (view.groups[inner].source, ObjectId::Group(inner))),
        )
        .collect();
    members.sort_unstable();
    brushes
        .chain(members.into_iter().map(|(_, member)| member))
        .collect()
}

/// Cut the links inside each linked copy that reach past it: TrenchBroom
/// leaves them, and then the group they reach nests one link in another,
/// which takes no edit in either. Groups linked to each other inside the
/// copy stay so, on one new id.
fn cut_inner_links(session: &mut Session<'_>, text: &str, dissolved: &[usize]) {
    let read = Table::of(&session.index.view);
    let mut table = Table::of(&session.index.view);
    let mut ids = GroupIds::of(&session.run.doc, text);
    for &copy in dissolved {
        if session.links.is_instance(copy) {
            let held = with_inner(session, copy);
            part(session, &mut table, &mut ids, copy, &[held]);
        }
    }
    table.write(session, &read);
}

fn not_a_group(session: &mut Session<'_>, object: ObjectId) {
    let around = session.index.view.enclosing_groups(object).next();
    let way = around.map_or(String::new(), |around| {
        let around = session.describe(ObjectId::Group(around));
        format!("; {around} is the group that holds it")
    });
    let problem = format!(
        "ungroup takes groups, and {} is not one{way}",
        session.describe(object)
    );
    session.problems.push(problem);
}
