//! What a merge decides over: each object of the three maps once, whichever
//! of them hold it.
//!
//! See: context/lib/build_pipeline.md §Merge

mod alike;
mod links;

use std::collections::{BTreeSet, HashMap};

use super::contents::Contents;
use super::motion::STILL;
use super::pair;
use super::side::Framed;
use crate::map::document::Entity;
use crate::map::index::Index;
use crate::map::merge_brushes::linked::Motion;
use crate::map::query::diff::pair::{Pairs, with_brushes, with_entities};
use crate::map::view::{Container, ObjectId, Owner};

/// Whose an object, a change or a choice is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Who {
    Ours,
    Theirs,
}

impl Who {
    pub(crate) const BOTH: [Self; 2] = [Self::Ours, Self::Theirs];

    pub(crate) fn other(self) -> Self {
        match self {
            Self::Ours => Self::Theirs,
            Self::Theirs => Self::Ours,
        }
    }

    fn at(self) -> usize {
        match self {
            Self::Ours => 1,
            Self::Theirs => 2,
        }
    }
}

/// One map as the merge compares it: the base, or a side with what it moved
/// whole put back.
#[derive(Clone, Copy)]
pub(super) struct Read<'i> {
    pub(super) index: &'i Index<'i>,
    pub(super) held: &'i Contents,
}

#[derive(Clone, Copy)]
pub(super) struct Side<'i> {
    /// As the file holds it.
    pub(super) file: &'i Index<'i>,
    pub(super) read: Read<'i>,
    pub(super) framed: &'i Framed,
}

impl Side<'_> {
    /// The motion from where the merge compares what `object` holds to where
    /// it stands.
    pub(super) fn moved(&self, object: ObjectId) -> Motion {
        match object {
            ObjectId::Group(group) => self.framed.groups[group],
            ObjectId::Entity(entity) => self.framed.entities[entity],
            _ => STILL,
        }
    }
}

/// One object: what it is in the base, in ours and in theirs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Subject {
    at: [Option<ObjectId>; 3],
}

impl Subject {
    pub(super) fn base(&self) -> Option<ObjectId> {
        self.at[0]
    }

    pub(super) fn of(&self, who: Who) -> Option<ObjectId> {
        self.at[who.at()]
    }

    /// What kind of object it is, as any map that holds it says.
    pub(super) fn any(&self) -> ObjectId {
        let mut held = self.at.iter().flatten();
        *held.next().expect("a map holds it")
    }

    pub(super) fn is_container(&self) -> bool {
        !matches!(self.any(), ObjectId::Brush(_) | ObjectId::Worldspawn)
    }
}

pub(super) struct Subjects<'i> {
    pub(super) base: Read<'i>,
    pub(super) sides: [Side<'i>; 2],
    pub(super) all: Vec<Subject>,
    of: [HashMap<ObjectId, usize>; 3],
    /// What holds each, by map.
    homes: [Vec<Option<usize>>; 3],
    /// Each link by the one number it has in every map.
    links: [HashMap<String, usize>; 3],
    /// Per map, the links more than one group holds.
    shared: [BTreeSet<usize>; 3],
}

impl<'i> Subjects<'i> {
    /// `known` is whether there is a base: without one, a side's objects pair
    /// with the other's as they would with a base's.
    pub(super) fn of(base: Read<'i>, sides: [Side<'i>; 2], known: bool) -> Self {
        let mut subjects = Self {
            base,
            sides,
            all: Vec::new(),
            of: Default::default(),
            homes: Default::default(),
            links: Default::default(),
            shared: Default::default(),
        };
        let pairs = sides.map(|side| &side.framed.pairs);
        for object in base.index.view.whole_objects() {
            let [ours, theirs] = pairs.map(|pairs| paired(pairs, object));
            subjects.add([Some(object), ours, theirs]);
        }
        if known {
            subjects.join_alike();
            subjects.add_layers();
            subjects.add_alike();
        } else {
            subjects.add_paired();
        }
        for (which, side) in [(1, sides[0]), (2, sides[1])] {
            for object in side.read.index.view.whole_objects() {
                if !subjects.of[which].contains_key(&object) {
                    let mut at = [None; 3];
                    at[which] = Some(object);
                    subjects.add(at);
                }
            }
        }
        for which in 0..3 {
            let index = subjects.map(which);
            subjects.homes[which] = subjects
                .all
                .iter()
                .map(|subject| {
                    let home = home_in(index, subject.at[which]?)?;
                    subjects.of[which].get(&home).copied()
                })
                .collect();
        }
        subjects.name_links();
        subjects
    }

    fn map(&self, which: usize) -> &'i Index<'i> {
        match which {
            0 => self.base.index,
            _ => self.sides[which - 1].read.index,
        }
    }

    fn add(&mut self, at: [Option<ObjectId>; 3]) -> usize {
        let number = self.all.len();
        for (of, object) in self.of.iter_mut().zip(at) {
            if let Some(object) = object {
                of.insert(object, number);
            }
        }
        self.all.push(Subject { at });
        number
    }

    /// What `who` adds, in file order.
    fn added(&self, who: Who) -> Vec<ObjectId> {
        let view = &self.side(who).read.index.view;
        view.whole_objects()
            .filter(|object| !self.of[who.at()].contains_key(object))
            .collect()
    }

    /// A layer both sides add is one layer where both give it one name.
    fn add_layers(&mut self) {
        let name = |side: &Side<'_>, object: ObjectId| match object {
            ObjectId::Layer(layer) => Some(side.read.index.view.layers[layer].name.clone()),
            _ => None,
        };
        let [ours, theirs] = self.sides;
        let mut named: HashMap<String, ObjectId> = HashMap::new();
        for object in self.added(Who::Ours) {
            if let Some(name) = name(&ours, object) {
                named.entry(name).or_insert(object);
            }
        }
        for object in self.added(Who::Theirs) {
            if let Some(held) = name(&theirs, object).and_then(|name| named.remove(&name)) {
                self.add([None, Some(held), Some(object)]);
            }
        }
    }

    /// Pair the sides with each other, as `diff` pairs two versions.
    fn add_paired(&mut self) {
        let [ours, theirs] = self.sides.map(|side| side.read);
        let pairs = pair::containers(ours.index, theirs.index, (ours.held, theirs.held)).pairs;
        let pairs = with_entities(ours.index, theirs.index, pairs);
        let pairs = with_brushes(ours.index, theirs.index, pairs);
        for object in self.added(Who::Ours) {
            if let Some(twin) = paired(&pairs, object) {
                self.add([None, Some(object), Some(twin)]);
            }
        }
    }

    pub(super) fn side(&self, who: Who) -> &Side<'i> {
        &self.sides[who.at() - 1]
    }

    /// `who`'s map as the merge compares it, or the base.
    pub(super) fn read(&self, who: Option<Who>) -> Read<'i> {
        who.map_or(self.base, |who| self.side(who).read)
    }

    /// The subject that `object` of `who`'s map is, or of the base.
    pub(super) fn subject_in(&self, who: Option<Who>, object: ObjectId) -> Option<usize> {
        self.of[who.map_or(0, Who::at)].get(&object).copied()
    }

    /// All that `who`'s group `container` holds, at any depth, groups too.
    pub(super) fn all_in(&self, who: Who, container: usize) -> Vec<usize> {
        (0..self.all.len())
            .filter(|&at| self.all[at].of(who).is_some() && self.is_in(who, at, container))
            .collect()
    }

    pub(super) fn based(&self, object: ObjectId) -> usize {
        self.of[0][&object]
    }

    /// What holds `subject` in `who`'s map: its brush entity, group or layer.
    pub(super) fn home(&self, who: Who, subject: usize) -> Option<usize> {
        self.homes[who.at()][subject]
    }

    pub(super) fn base_home(&self, subject: usize) -> Option<usize> {
        self.homes[0][subject]
    }

    /// Its entity as the merge compares it; `None` for a brush and for the
    /// default layer.
    pub(super) fn entity(&self, who: Option<Who>, subject: usize) -> Option<&'i Entity> {
        let which = who.map_or(0, Who::at);
        entity_in(self.map(which), self.all[subject].at[which]?)
    }

    /// Its entity as the file holds it.
    pub(super) fn in_file(&self, who: Who, subject: usize) -> Option<&'i Entity> {
        entity_in(self.side(who).file, self.all[subject].of(who)?)
    }

    /// What a brush holds, as a hash.
    pub(super) fn body(&self, who: Option<Who>, subject: usize) -> Option<u64> {
        let which = who.map_or(0, Who::at);
        let ObjectId::Brush(brush) = self.all[subject].at[which]? else {
            return None;
        };
        let held = match who {
            None => self.base.held,
            Some(who) => self.side(who).read.held,
        };
        Some(held.brushes[brush])
    }

    /// The link a group is on.
    pub(super) fn link(&self, who: Option<Who>, subject: usize) -> Option<usize> {
        let which = who.map_or(0, Who::at);
        let ObjectId::Group(group) = self.all[subject].at[which]? else {
            return None;
        };
        let id = self.map(which).view.groups[group].link_id.as_deref()?;
        self.links[which].get(id).copied()
    }

    /// Whether more than one group of the base is on `link`.
    pub(super) fn is_shared(&self, link: usize) -> bool {
        self.shared[0].contains(&link)
    }

    /// Whether the two sides add a group on links that are not one, of which
    /// either has another copy.
    pub(super) fn linked_apart(&self, subject: usize) -> bool {
        let links = Who::BOTH.map(|who| self.link(Some(who), subject));
        let shared = |who: Who| {
            links[who.at() - 1].is_some_and(|link| self.shared[who.at()].contains(&link))
        };
        links[0] != links[1] && Who::BOTH.into_iter().any(shared)
    }

    /// Whether `who` put a group on another link than the base has it on, or
    /// took it off one. An id on a link of one says nothing.
    pub(super) fn relinked(&self, who: Who, subject: usize) -> bool {
        let (a, b) = (self.link(None, subject), self.link(Some(who), subject));
        a != b
            && (a.is_some_and(|link| self.shared[0].contains(&link))
                || b.is_some_and(|link| self.shared[who.at()].contains(&link)))
    }

    /// The motion a container made of its own, beside what holds it.
    pub(super) fn motion(&self, who: Who, subject: usize) -> Option<Motion> {
        let object = self.all[subject].of(who)?;
        let side = self.side(who);
        let moved = side.moved(object);
        let around = self.around(who, subject);
        if moved == around {
            return Some(STILL);
        }
        Some(around.inverse().after(&moved).tidy())
    }

    /// The motion of what holds `subject` in `who`'s map.
    pub(super) fn around(&self, who: Who, subject: usize) -> Motion {
        self.home(who, subject)
            .and_then(|home| self.all[home].of(who))
            .map_or(STILL, |home| self.side(who).moved(home))
    }

    /// Whether `subject` lies in `container` in `who`'s map, at any depth.
    pub(super) fn is_in(&self, who: Who, subject: usize, container: usize) -> bool {
        self.lies_in(who.at(), subject, container)
    }

    /// [`Subjects::is_in`], in the base.
    pub(super) fn was_in(&self, subject: usize, container: usize) -> bool {
        self.lies_in(0, subject, container)
    }

    fn lies_in(&self, which: usize, subject: usize, container: usize) -> bool {
        let mut at = self.homes[which][subject];
        while let Some(home) = at {
            if home == container {
                return true;
            }
            at = self.homes[which][home];
        }
        false
    }
}

fn entity_in<'i>(index: &Index<'i>, object: ObjectId) -> Option<&'i Entity> {
    let view = &index.view;
    let source = match object {
        ObjectId::Worldspawn => view.worldspawn?,
        ObjectId::Entity(entity) => view.entities[entity].source,
        ObjectId::Group(group) => view.groups[group].source,
        ObjectId::Layer(layer) => view.layers[layer].source?,
        _ => return None,
    };
    Some(&view.document.entities[source])
}

/// What holds `object`, as an object.
fn home_in(index: &Index<'_>, object: ObjectId) -> Option<ObjectId> {
    if let ObjectId::Brush(brush) = object
        && let Owner::Entity(entity) = index.view.brushes[brush].owner
    {
        return Some(ObjectId::Entity(entity));
    }
    Some(match index.view.container_of(object)? {
        Container::Group(group) => ObjectId::Group(group),
        Container::Layer(layer) => ObjectId::Layer(layer),
    })
}

fn paired(pairs: &Pairs, object: ObjectId) -> Option<ObjectId> {
    match object {
        ObjectId::Worldspawn => pairs.worldspawn.then_some(object),
        ObjectId::Entity(at) => pairs.entities.forward[at].map(ObjectId::Entity),
        ObjectId::Group(at) => pairs.groups.forward[at].map(ObjectId::Group),
        ObjectId::Layer(at) => pairs.layers.forward[at].map(ObjectId::Layer),
        ObjectId::Brush(at) => pairs.brushes.forward[at].map(ObjectId::Brush),
        ObjectId::Face(_) | ObjectId::Region(_) => None,
    }
}
