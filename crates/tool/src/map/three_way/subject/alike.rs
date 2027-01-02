//! What both sides did alike, and so once.
//!
//! See: context/lib/build_pipeline.md §Merge

use super::home_in;
use std::collections::BTreeSet;
use std::collections::HashMap;

use super::{Subjects, Who};
use crate::map::index::LABEL_KEY;
use crate::map::prefab::InstanceName;
use crate::map::three_way::things::meets;
use crate::map::view::ObjectId;

impl Subjects<'_> {
    /// What one side seems to add, and the other made of an object that the
    /// first seems to have taken out, is that object, changed alike: one of
    /// several changes hid it from the pairing.
    pub(super) fn join_alike(&mut self) {
        for (made, seems) in [(Who::Ours, Who::Theirs), (Who::Theirs, Who::Ours)] {
            let mut added: HashMap<(usize, u64), Vec<ObjectId>> = HashMap::new();
            for object in self.added(seems).into_iter().rev() {
                if !matches!(object, ObjectId::Group(_))
                    && let Some(key) = self.alike_by(seems, object)
                {
                    added.entry(key).or_default().push(object);
                }
            }
            for number in 0..self.all.len() {
                let subject = self.all[number];
                let Some(object) = subject.of(made) else {
                    continue;
                };
                // A thing like it elsewhere, which the pairing took it for.
                let other = subject.of(seems);
                if matches!(object, ObjectId::Group(_) | ObjectId::Layer(_))
                    || other.is_some()
                        && !(self.reshaped(made, number) && self.reshaped(seems, number))
                {
                    continue;
                }
                let key = self.holds(made, object);
                if other.is_some_and(|other| self.holds(seems, other) == key) {
                    continue;
                }
                let twins = key.and_then(|key| added.get_mut(&key));
                let Some(twin) = twins.and_then(Vec::pop) else {
                    continue;
                };
                if let Some(other) = other {
                    self.of[seems.at()].remove(&other);
                    if let Some(key) = self.holds(seems, other) {
                        added.entry(key).or_default().push(other);
                    }
                }
                self.all[number].at[seems.at()] = Some(twin);
                self.of[seems.at()].insert(twin, number);
            }
            self.part_alike(made, seems, &added);
        }
    }

    /// Whether `who` changed what a brush or an entity of the base holds.
    fn reshaped(&self, who: Who, number: usize) -> bool {
        let subject = self.all[number];
        let (held, stood) = (self.side(who).read.held, self.base.held);
        match (subject.base(), subject.of(who)) {
            (Some(ObjectId::Brush(a)), Some(ObjectId::Brush(b))) => {
                stood.brushes[a] != held.brushes[b]
            }
            (Some(ObjectId::Entity(a)), Some(ObjectId::Entity(b))) => {
                stood.entities[a] != held.entities[b]
            }
            _ => false,
        }
    }

    /// A brush that `cut` cut up, and that `seems`, which holds the same
    /// pieces, seems to have moved: that side cut it too, and what the
    /// pairing took for it is new.
    fn part_alike(&mut self, cut: Who, seems: Who, added: &HashMap<(usize, u64), Vec<ObjectId>>) {
        // `cut` loses none of its own here.
        let pieces = std::cell::LazyCell::new(|| self.added(cut));
        let mut taken: Vec<(usize, ObjectId)> = Vec::new();
        for number in 0..self.all.len() {
            let subject = self.all[number];
            let (Some(ObjectId::Brush(stood)), None, Some(moved)) =
                (subject.base(), subject.of(cut), subject.of(seems))
            else {
                continue;
            };
            let held = &self.base.index.view.brushes[stood];
            let (Some(hull), bounds) = (held.hull, &held.bounds) else {
                continue;
            };
            if !self.reshaped(seems, number) {
                continue;
            }
            let view = &self.side(cut).read.index.view;
            let is_there = |object: &ObjectId| match *object {
                ObjectId::Brush(brush) => {
                    let piece = &view.brushes[brush];
                    meets(&piece.bounds, bounds)
                        && piece.hull.is_some_and(|piece| piece.overlaps(hull))
                }
                _ => false,
            };
            let pieces: Vec<ObjectId> = pieces.iter().copied().filter(is_there).collect();
            let is_held = |&piece: &ObjectId| {
                let key = self.holds(cut, piece);
                let twins = key.and_then(|key| added.get(&key));
                twins.is_some_and(|twins| !twins.is_empty())
            };
            if !pieces.is_empty() && pieces.iter().all(is_held) {
                taken.push((number, moved));
            }
        }
        for (number, moved) in taken {
            self.of[seems.at()].remove(&moved);
            self.all[number].at[seems.at()] = None;
        }
    }

    /// What both sides add alike, in one place, is one object.
    pub(super) fn add_alike(&mut self) {
        let (ours, theirs) = (self.added(Who::Ours), self.added(Who::Theirs));
        let sides = self.sides;
        // Kind by kind, and group depth by group depth, so that each one's
        // home is settled when it is looked for.
        let rank = |who: Who, object: ObjectId| match object {
            ObjectId::Group(_) => {
                let view = &sides[who.at() - 1].read.index.view;
                (0, view.enclosing_groups(object).count())
            }
            ObjectId::Entity(_) => (1, 0),
            _ => (2, 0),
        };
        let ranks: BTreeSet<(usize, usize)> = theirs
            .iter()
            .map(|&object| rank(Who::Theirs, object))
            .collect();
        for level in ranks {
            let at = |who: Who, added: &[ObjectId]| -> Vec<ObjectId> {
                let added = added.iter().copied();
                added.filter(|&object| rank(who, object) == level).collect()
            };
            let (ours, theirs) = (at(Who::Ours, &ours), at(Who::Theirs, &theirs));
            // Under one home first. Then where one side took the home of the
            // other's out, and keeps what it held elsewhere.
            for homes in [true, false] {
                let mut held: HashMap<(usize, u64), Vec<ObjectId>> = HashMap::new();
                for &object in ours.iter().rev() {
                    if let Some((home, holds)) = self.alike_by(Who::Ours, object) {
                        let home = if homes { home } else { 0 };
                        held.entry((home, holds)).or_default().push(object);
                    }
                }
                for &object in &theirs {
                    let Some((home, holds)) = self.alike_by(Who::Theirs, object) else {
                        continue;
                    };
                    let found = held.get_mut(&(if homes { home } else { 0 }, holds));
                    let Some(twins) = found else {
                        continue;
                    };
                    let at = twins
                        .iter()
                        .rposition(|&twin| homes || self.lost_home(twin, object));
                    if let Some(twin) = at.map(|at| twins.remove(at)) {
                        self.add([None, Some(twin), Some(object)]);
                    }
                }
            }
        }
        self.add_parts();
    }

    /// A part that a new version of a prefab brings both copies of an
    /// instance is one, by its label, whatever either side then set in it.
    fn add_parts(&mut self) {
        let parts = |who: Who| {
            let mut found: HashMap<(usize, String), Vec<ObjectId>> = HashMap::new();
            let view = &self.side(who).read.index.view;
            for object in self.added(who) {
                let ObjectId::Entity(entity) = object else {
                    continue;
                };
                let Some(label) = view.entity(entity).property(LABEL_KEY) else {
                    continue;
                };
                let around = view.enclosing_groups(object);
                let instances =
                    around.filter(|&group| InstanceName::read(&view.groups[group].name).is_some());
                let instance = instances.last().map(ObjectId::Group);
                if let Some(instance) = instance.and_then(|at| self.subject_in(Some(who), at)) {
                    let parts = found.entry((instance, label.to_string())).or_default();
                    parts.push(object);
                }
            }
            found
        };
        let [ours, theirs] = Who::BOTH.map(parts);
        let mut pairs: Vec<(ObjectId, ObjectId)> = Vec::new();
        for (key, ours) in ours {
            if let ([a], Some([b])) = (&ours[..], theirs.get(&key).map(Vec::as_slice)) {
                pairs.push((*a, *b));
            }
        }
        pairs.sort_unstable();
        for (a, b) in pairs {
            self.add([None, Some(a), Some(b)]);
        }
    }

    /// Whether one side took out what holds the twin that the other added.
    fn lost_home(&self, ours: ObjectId, theirs: ObjectId) -> bool {
        let lost = |who: Who, object: ObjectId| {
            let home = self.added_home(who, object).map(|home| self.all[home]);
            home.is_some_and(|home| home.base().is_some() && home.of(who.other()).is_none())
        };
        lost(Who::Ours, ours) || lost(Who::Theirs, theirs)
    }

    fn added_home(&self, who: Who, object: ObjectId) -> Option<usize> {
        let home = home_in(self.side(who).read.index, object)?;
        self.of[who.at()].get(&home).copied()
    }

    /// [`Subjects::holds`] of an object that no subject is yet.
    fn alike_by(&self, who: Who, object: ObjectId) -> Option<(usize, u64)> {
        if self.of[who.at()].contains_key(&object) {
            return None;
        }
        self.holds(who, object)
    }

    /// What holds an object, where another side has that too, and what it
    /// holds.
    fn holds(&self, who: Who, object: ObjectId) -> Option<(usize, u64)> {
        let read = &self.side(who).read;
        let home = self.added_home(who, object)?;
        let held = match object {
            ObjectId::Group(group) => read.held.groups[group],
            ObjectId::Entity(entity) => read.held.entities[entity],
            ObjectId::Brush(brush) => read.held.brushes[brush],
            _ => return None,
        };
        Some((home, held))
    }
}
