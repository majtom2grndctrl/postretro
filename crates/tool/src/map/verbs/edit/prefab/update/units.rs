//! What an update writes together or not at all: a link of instances, and
//! those its linked rooms tie to it.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use super::super::super::Opening;
use super::super::super::ending::Read;
use super::super::super::linked::Links;
use crate::map::document::NodeId;
use crate::map::index::Index;
use crate::map::prefab::{Copy, Edit, InstanceLink, Source, State, instance_links};
use crate::map::view::{Group, ObjectId, View};

/// Every copy one write must reach alike.
pub(super) struct Unit {
    /// The copies as one link, by their groups in the map as read: another
    /// map's stand elsewhere, so [`Unit::link_in`] alone gives it out.
    link: InstanceLink,
    /// The node of each copy, which holds through every write.
    pub(super) nodes: Vec<NodeId>,
    /// Which link id each copy is on: a group inside follows its counterpart
    /// in the copies on the same one.
    pub(super) on: Vec<usize>,
    /// Why the rooms around the copies cannot stay linked, where they cannot.
    pub(super) apart: Option<String>,
}

/// How an update writes a unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Act {
    /// Give each copy the name of the prefab's version now.
    Rename,
    Rebuild,
}

impl Unit {
    pub(super) fn prefab(&self) -> &str {
        &self.link.prefab
    }

    /// As the run found it.
    pub(super) fn state(&self) -> State {
        self.link.state
    }

    /// Whether there is a prefab to hold it against.
    pub(super) fn has_prefab(&self) -> bool {
        self.link.present.is_ok()
    }

    /// The copies `view` still holds: the place of each among them, and its
    /// group there.
    pub(super) fn copies_in<'v>(
        &'v self,
        view: &'v View<'_>,
    ) -> impl Iterator<Item = (usize, usize)> + 'v {
        let nodes = self.nodes.iter().enumerate();
        nodes.filter_map(|(at, &node)| match view.object_at(node) {
            Some(ObjectId::Group(group)) => Some((at, group)),
            _ => None,
        })
    }

    /// The link as `view` holds it, without the copies `gone`; `None` where
    /// none is left.
    pub(super) fn link_in(&self, view: &View<'_>, gone: &HashSet<NodeId>) -> Option<InstanceLink> {
        let stands = self.copies_in(view);
        let stands = stands.filter(|&(at, _)| !gone.contains(&self.nodes[at]));
        let copies = stands.map(|(at, group)| Copy {
            group,
            ..self.link.copies[at].clone()
        });
        let mut link = InstanceLink {
            copies: copies.collect(),
            ..self.link.clone()
        };
        let worst = link.copies.iter().map(|copy| copy.state).max()?;
        if link.present.is_ok() {
            link.state = worst;
        }
        Some(link)
    }

    /// `None` for one to be left whatever the map holds, whose `says` tells
    /// why.
    pub(super) fn act(&self, overwrite: bool) -> Option<Act> {
        match self.link.state {
            State::NoUsablePrefab => None,
            State::Current => Some(Act::Rename),
            State::Outdated => Some(Act::Rebuild),
            State::Edited => (overwrite && self.link.rebuilds()).then_some(Act::Rebuild),
        }
    }

    /// Whether a new name alone would make an edit of a copy that holds none:
    /// its faces are stated by other points than the prefab's, so once that
    /// changes, what the copy holds would not match the version it names.
    pub(super) fn needs_restating(
        &self,
        opening: &Opening,
        view: &View<'_>,
        source: &Source,
    ) -> bool {
        let name = source.instance_name(self.prefab());
        let behind = self.copies_in(view).map(|(_, group)| group);
        let behind: Vec<usize> = behind
            .filter(|&group| view.groups[group].name != name)
            .collect();
        if behind.is_empty() {
            return false;
        }
        let file = Path::new(&opening.input.typed);
        let fits = source.as_rebuilt(view, &behind, file, &opening.definitions);
        fits.iter().any(|fit| !fit.sound)
    }
}

/// Every unit of the map `opening` holds, in file order.
pub(super) fn units(opening: &Opening, read: &Read<'_>) -> Vec<Unit> {
    let Read { index, links } = read;
    let view = &index.view;
    let file = Path::new(&opening.input.typed);
    let found = instance_links(index, file, &opening.definitions);
    let mut tied = Tied::of(&found);
    for (at, link) in found.iter().enumerate() {
        for copy in &link.copies {
            tied.by_rooms(view, links, at, copy.group);
        }
    }
    let mut units: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for at in 0..found.len() {
        units.entry(tied.first(at)).or_default().push(at);
    }
    let units = units.into_values();
    units
        .map(|members| {
            let strays = members.iter().flat_map(|&at| &tied.strays[at]);
            let strays: Vec<usize> = strays.copied().collect();
            let apart = members.iter().flat_map(|&at| &tied.apart[at]);
            let apart: Vec<(usize, String)> = apart.cloned().collect();
            let on: Vec<(usize, &InstanceLink)> =
                members.iter().map(|&at| (at, &found[at])).collect();
            unit(index, &on, &strays, &apart)
        })
        .collect()
}

/// Which links stand for each other in the copies of a linked room.
struct Tied {
    /// By link, one it is tied to, itself for the first of a unit.
    to: Vec<usize>,
    /// The link each instance's group is on.
    of_group: BTreeMap<usize, usize>,
    /// By link, the groups no prefab's name marks that stand where one of its
    /// copies does.
    strays: Vec<Vec<usize>>,
    /// By link, each linked room around a copy whose own copies differ, and
    /// how.
    apart: Vec<Vec<(usize, String)>>,
}

impl Tied {
    fn of(found: &[InstanceLink]) -> Self {
        let groups = found.iter().enumerate().flat_map(|(at, link)| {
            let copies = link.copies.iter();
            copies.map(move |copy| (copy.group, at))
        });
        Self {
            to: (0..found.len()).collect(),
            of_group: groups.collect(),
            strays: vec![Vec::new(); found.len()],
            apart: vec![Vec::new(); found.len()],
        }
    }

    fn first(&self, at: usize) -> usize {
        let mut at = at;
        while self.to[at] != at {
            at = self.to[at];
        }
        at
    }

    fn tie(&mut self, one: usize, other: usize) {
        let (one, other) = (self.first(one), self.first(other));
        self.to[one.max(other)] = one.min(other);
    }

    /// Tie link `at` to what stands where its copy `group` does, in each copy
    /// of each linked room around that.
    fn by_rooms(&mut self, view: &View<'_>, links: &Links, at: usize, group: usize) {
        let source = view.groups[group].source;
        let rooms = view.enclosing_groups(ObjectId::Group(group));
        for room in rooms.filter(|&room| links.is_instance(room)) {
            let copies = match links.in_each_copy(view.document, room, &[source]) {
                Ok(copies) => copies,
                Err(reason) => {
                    self.apart[at].push((room, reason));
                    continue;
                }
            };
            for copy in copies {
                let there = |held: &Group| held.source == copy.members[0];
                let Some(there) = view.groups.iter().position(there) else {
                    continue;
                };
                match self.of_group.get(&there) {
                    Some(&other) => self.tie(at, other),
                    None => self.strays[at].push(there),
                }
            }
        }
    }
}

fn unit(
    index: &Index<'_>,
    members: &[(usize, &InstanceLink)],
    strays: &[usize],
    apart: &[(usize, String)],
) -> Unit {
    let view = &index.view;
    let most = members
        .iter()
        .rev()
        .max_by_key(|(_, link)| link.copies.len());
    let mut link = most.expect("a unit has a link").1.clone();
    let mut copies: Vec<(usize, Copy)> = Vec::new();
    for &(on, held) in members {
        copies.extend(held.copies.iter().cloned().map(|mut copy| {
            if held.prefab != link.prefab {
                copy.state = State::Edited;
                copy.edit = Some(Edit::OtherPrefab(held.prefab.clone()));
            }
            (on, copy)
        }));
    }
    for &group in strays {
        if !copies.iter().any(|(_, copy)| copy.group == group) {
            let copy = Copy {
                group,
                state: State::Edited,
                edit: Some(Edit::Renamed(view.groups[group].name.clone())),
                version: None,
            };
            copies.push((members[0].0, copy));
        }
    }
    copies.sort_by_key(|(_, copy)| copy.group);
    let (on, copies): (Vec<usize>, Vec<Copy>) = copies.into_iter().unzip();
    if link.present.is_ok() {
        let worst = copies.iter().map(|copy| copy.state).max();
        link.state = worst.expect("a unit has a copy");
    }
    link.copies = copies;
    let nodes = link.copies.iter();
    let nodes = nodes.map(|copy| view.document.entities[view.groups[copy.group].source].id);
    Unit {
        nodes: nodes.collect(),
        on,
        apart: apart
            .iter()
            .find(|(room, _)| !alike(index, *room, &link))
            .map(|(_, reason)| reason.clone()),
        link,
    }
}

/// Whether each copy of `room` holds as many copies of `link`. An edit in one
/// instance alone keeps the rooms from being proved copies, and a rebuild of
/// them all mends that.
fn alike(index: &Index<'_>, room: usize, link: &InstanceLink) -> bool {
    let groups = &index.view.groups;
    let rooms = (0..groups.len()).filter(|&other| groups[other].link_id == groups[room].link_id);
    let held = |room: usize| {
        let copies = link.copies.iter();
        copies
            .filter(|copy| index.contains(room, ObjectId::Group(copy.group)))
            .count()
    };
    let mut held = rooms.map(held);
    let first = held.next();
    held.all(|held| Some(held) == first)
}
