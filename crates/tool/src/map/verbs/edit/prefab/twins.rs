//! A group and its copies: those on its link, and those that only follow a
//! linked room around it. What is written in one is written in all.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::{BTreeSet, HashMap};

use glam::DVec3;

use super::super::Session;
use super::contents::Contents;
use crate::map::merge::linked::{Motion, parse_placement};
use crate::map::view::{ObjectId, View};

/// One copy, the group itself first among them.
#[derive(Debug, Clone)]
pub(super) struct Twin {
    pub(super) group: usize,
    /// From the group onto this copy.
    pub(super) motion: Motion,
    /// The counterpart of each group inside, in file order of the first.
    pub(super) groups: Vec<usize>,
    /// The counterpart of each entity inside, by its place in the document.
    pub(super) entities: Vec<usize>,
}

/// The prefab's frame onto the map, for an instance whose place reads.
pub(super) fn standing(view: &View<'_>, group: usize) -> Option<Motion> {
    let entity = &view.document.entities[view.groups[group].source];
    match entity.property("_tb_transformation") {
        Some(text) => Some(Motion::placed(&parse_placement(text)?)?.tidy()),
        None => Some(Motion::shift(DVec3::ZERO)),
    }
}

/// Group `group` and each of its copies. `Err` where they are not proved
/// copies of each other, naming what to unlink.
pub(super) fn twins(session: &Session<'_>, group: usize) -> Result<Vec<Twin>, String> {
    let view = &session.index.view;
    let contents = Contents {
        view,
        group: Some(group),
    };
    let mut twins = vec![Twin {
        group,
        motion: Motion::shift(DVec3::ZERO),
        groups: contents.groups().collect(),
        entities: contents
            .entities()
            .map(|at| view.entities[at].source)
            .collect(),
    }];
    let groups = view.groups.iter().enumerate();
    let by_source: HashMap<usize, usize> = groups.map(|(at, group)| (group.source, at)).collect();
    let mut at = 0;
    while let Some(from) = twins.get(at).cloned() {
        // The group and what it holds, as members of a copy around it.
        let mut held = vec![view.groups[from.group].source];
        held.extend(from.groups.iter().map(|&inner| view.groups[inner].source));
        held.extend(&from.entities);
        let around = std::iter::once((from.group, &held[1..])).chain(
            view.enclosing_groups(ObjectId::Group(from.group))
                .map(|around| (around, &held[..])),
        );
        for (around, members) in around.filter(|&(around, _)| session.links.is_instance(around)) {
            let copies = session.links.in_each_copy(view.document, around, members)?;
            for copy in copies {
                let (group, inside) = match copy.members.split_first() {
                    Some((group, inside)) if around != from.group => (by_source[group], inside),
                    _ => (copy.group, &copy.members[..]),
                };
                if twins.iter().any(|twin| twin.group == group) {
                    continue;
                }
                let (groups, entities) = inside.split_at(from.groups.len());
                twins.push(Twin {
                    group,
                    motion: copy.motion.after(&from.motion).tidy(),
                    groups: groups.iter().map(|source| by_source[source]).collect(),
                    entities: entities.to_vec(),
                });
            }
        }
        at += 1;
    }
    Ok(twins)
}

/// The groups to unlink, in one run, for `group` to follow none of `twins`:
/// itself, and each linked room around it, as far as each ties it to more.
pub(super) fn ties(session: &Session<'_>, group: usize, twins: &[Twin]) -> Vec<usize> {
    let view = &session.index.view;
    let within = |around: usize| {
        let inside = |twin: &&Twin| {
            twin.group == around || session.index.contains(around, ObjectId::Group(twin.group))
        };
        twins.iter().filter(inside).count()
    };
    let rooms = view.enclosing_groups(ObjectId::Group(group));
    let rooms = rooms.filter(|&around| session.links.is_instance(around));
    let mut ties = Vec::new();
    let mut inner = (group, 1);
    for (around, held) in rooms
        .map(|around| (around, within(around)))
        .chain([(group, twins.len())])
    {
        if held > inner.1 {
            ties.push(inner.0);
        }
        inner = (around, held);
    }
    ties
}

/// A link id the groups inside the copies hold, that none of them may keep.
pub(super) struct Cut {
    pub(super) link: String,
    /// Which of the groups inside held it, by place.
    pub(super) places: Vec<usize>,
    /// The groups on it outside every copy; none where it only ties groups
    /// inside a copy to each other.
    pub(super) outside: Vec<usize>,
}

/// Each link id that could not stay on the groups inside `twins`: one that
/// ties two groups of one copy, or one of them to a group outside them all.
pub(super) fn cuts(view: &View<'_>, twins: &[Twin]) -> Vec<Cut> {
    let link = |group: usize| {
        let link = view.groups[group].link_id.as_deref();
        link.filter(|link| !link.is_empty())
    };
    let inside: BTreeSet<usize> = twins
        .iter()
        .flat_map(|twin| &twin.groups)
        .copied()
        .collect();
    let mut cuts: Vec<Cut> = Vec::new();
    for place in 0..twins[0].groups.len() {
        for twin in twins {
            let Some(id) = link(twin.groups[place]) else {
                continue;
            };
            if let Some(cut) = cuts.iter_mut().find(|cut| cut.link == id) {
                if !cut.places.contains(&place) {
                    cut.places.push(place);
                }
                continue;
            }
            let holders = (0..view.groups.len()).filter(|&group| link(group) == Some(id));
            cuts.push(Cut {
                link: id.to_string(),
                places: vec![place],
                outside: holders.filter(|group| !inside.contains(group)).collect(),
            });
        }
    }
    cuts.retain(|cut| cut.places.len() > 1 || !cut.outside.is_empty());
    cuts
}
