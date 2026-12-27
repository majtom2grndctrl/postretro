//! The report on lights a run gave to another mover, or to none: which
//! mover a light rides follows from its group, so grouping a door with a
//! hall's lamps sends them along with it. `redirects` says it of every other
//! reference.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashMap;

use super::chain::Lineage;
use crate::map::carried_lights::{Ride, Unbound, carried_lights};
use crate::map::document::NodeId;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::view::{ObjectId, View};

/// One line per change of mover, naming every light it holds for. A light
/// the run added rode nothing before, unless it is a copy, by `copied`,
/// riding the copy of what a source of it rode, or rides now.
pub(super) fn changes(before: &Index<'_>, after: &Index<'_>, copied: &Lineage) -> Vec<String> {
    let read: HashMap<NodeId, usize> = nodes(&before.view).map(|(at, id)| (id, at)).collect();
    let rode: HashMap<usize, usize> = carried_lights(&before.view)
        .into_iter()
        .filter_map(|(light, ride)| Some((light, ride.ok()?.mover)))
        .collect();
    let still: HashMap<NodeId, usize> = nodes(&after.view).map(|(at, id)| (id, at)).collect();
    let rides = carried_lights(&after.view);
    // The mover each light rode, and rides, by node.
    let mut movers: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
    for (&light, &mover) in &rode {
        let light = node(&before.view, light);
        movers
            .entry(light)
            .or_default()
            .push(node(&before.view, mover));
    }
    for (light, ride) in &rides {
        if let Ok(ride) = ride {
            let light = node(&after.view, *light);
            movers
                .entry(light)
                .or_default()
                .push(node(&after.view, ride.mover));
        }
    }
    let follows = |light: NodeId, mover: NodeId| {
        copied
            .sources(light)
            .filter_map(|source| movers.get(&source))
            .any(|movers| copied.sources(mover).any(|source| movers.contains(&source)))
    };
    // By what it says before and after the lights, in the order they come.
    let mut lines: Vec<(Change, Vec<usize>)> = Vec::new();
    for (light, ride) in rides {
        let id = node(&after.view, light);
        let was = read.get(&id).and_then(|light| rode.get(light)).copied();
        let was_node = was.map(|mover| node(&before.view, mover));
        let now_node = ride.as_ref().ok().map(|ride| node(&after.view, ride.mover));
        if was_node == now_node {
            continue;
        }
        if now_node.is_some_and(|mover| follows(id, mover)) {
            continue;
        }
        // The mover as it is addressed now, or as it was when it is gone.
        let was = was.zip(was_node).map(|(mover, id)| match still.get(&id) {
            Some(&mover) => (named(after, mover), true),
            None => (named(before, mover), false),
        });
        let change = Change { was, now: ride };
        match lines.iter_mut().find(|(held, _)| *held == change) {
            Some((_, lights)) => lights.push(light),
            None => lines.push((change, vec![light])),
        }
    }
    lines
        .into_iter()
        .map(|(change, lights)| change.line(after, &lights))
        .collect()
}

/// What lights rode, by name and whether it still stands, and ride now.
#[derive(PartialEq)]
struct Change {
    was: Option<(String, bool)>,
    now: Result<Ride, Unbound>,
}

impl Change {
    fn line(&self, after: &Index<'_>, lights: &[usize]) -> String {
        let one = lights.len() == 1;
        let it = if one { "it" } else { "they" };
        let its = if one { "its" } else { "their" };
        let lights = list(after, lights);
        let was = self.was.as_ref();
        let was = was.map_or("nothing", |(mover, _)| mover.as_str());
        let ride = match &self.now {
            Ok(ride) => ride,
            Err(why) => {
                let rides = if one { "rides" } else { "ride" };
                let gone = self.was.as_ref().is_some_and(|(_, stands)| !stands);
                let why = if gone {
                    "the edit removed it".to_string()
                } else {
                    unbound(after, why, its)
                };
                return format!("{lights} no longer {rides} {was}: {why}");
            }
        };
        let rides = if one { "rides" } else { "ride" };
        let mover = named(after, ride.mover);
        if ride.by_carrier {
            return format!(
                "{lights} now {rides} {mover}, which {its} `carrier` names; {it} rode {was} before"
            );
        }
        format!(
            "{lights} now {rides} {mover}, the one mover in {its} group; {it} rode {was} before. To \
             leave a light still, put the mover and what should ride it in a group of their own; \
             `carrier` gives a light another mover"
        )
    }
}

/// Why a light rides nothing now, and what would bind it.
fn unbound(after: &Index<'_>, why: &Unbound, its: &str) -> String {
    match why {
        Unbound::NotDynamic => "only a dynamic light that is not bake-only rides a mover".into(),
        Unbound::NoMover => format!(
            "no mover shares {its} group now; put them in one group, or name the mover in \
             `carrier`"
        ),
        Unbound::Nameless(mover) => format!(
            "{}, the mover in {its} group, has no `name`, and only a named mover carries; `set` \
             one",
            named(after, *mover)
        ),
        Unbound::Several(movers) => format!(
            "{its} group now holds {} movers, {}, and then none carries; put the mover and what \
             should ride it in a group of their own, or name one in `carrier`",
            movers.len(),
            list(after, movers)
        ),
        Unbound::Missing(name) => {
            format!("{its} `carrier` names `{name}`, and no mover has that `name`")
        }
        Unbound::SameName(name, movers) => {
            let named = format!(
                "{} are all named `{name}` and equally close, and then none carries",
                list(after, movers)
            );
            match linked_copy(&after.view, movers) {
                Some(copy) => format!(
                    "{named}; a `set` in one linked copy reaches every copy, so `unlink {}` \
                     first, then `set` a `name` of its own there, and so in all copies but one",
                    shell_word(after.descriptor(ObjectId::Group(copy)))
                ),
                None => format!("{named}; `set` a `name` of its own on all but one"),
            }
        }
    }
}

/// The outermost group around one of `movers` that is linked with another
/// around a mover before it.
pub(super) fn linked_copy(view: &View<'_>, movers: &[usize]) -> Option<usize> {
    let mut around: Vec<usize> = Vec::new();
    for &mover in movers {
        let groups: Vec<usize> = view.enclosing_groups(ObjectId::Entity(mover)).collect();
        let linked = |&&group: &&usize| {
            let link = view.groups[group].link_id.as_ref();
            link.is_some()
                && around
                    .iter()
                    .any(|&other| other != group && view.groups[other].link_id.as_ref() == link)
        };
        if let Some(&copy) = groups.iter().rev().find(linked) {
            return Some(copy);
        }
        around.extend(groups);
    }
    None
}

fn nodes<'a>(view: &'a View<'_>) -> impl Iterator<Item = (usize, NodeId)> + 'a {
    (0..view.entities.len()).map(|entity| (entity, node(view, entity)))
}

fn node(view: &View<'_>, entity: usize) -> NodeId {
    view.document.entities[view.entities[entity].source].id
}

fn named(index: &Index<'_>, entity: usize) -> String {
    shell_word(index.descriptor(ObjectId::Entity(entity))).into_owned()
}

fn list(index: &Index<'_>, entities: &[usize]) -> String {
    let names: Vec<String> = entities
        .iter()
        .map(|&entity| named(index, entity))
        .collect();
    names.join(", ")
}
