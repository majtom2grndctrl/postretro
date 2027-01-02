//! The keys of each object of the result: its own, its place, its link and
//! its id.
//!
//! See: context/lib/build_pipeline.md §Merge

use crate::map::document::Entity;
use crate::map::document::NodeId;
use crate::map::edit::facing::is_facing_key;
use crate::map::edit::ids::SORT_INDEX_KEY;
use crate::map::edit::ids::next_sort_index;
use crate::map::edit::ops::TRANSFORMATION_KEY;
use crate::map::prefab::InstanceName;
use crate::map::three_way::keys::is_tree;
use crate::map::three_way::subject::Who;
use crate::map::view::ObjectId;
use crate::map::view::View;
use crate::map::view::containers::GROUP_KEY;
use crate::map::view::containers::ID_KEY;
use crate::map::view::containers::LAYER_KEY;
use crate::map::view::containers::LINK_KEY;
use crate::map::view::containers::TB_NAME_KEY;
use crate::map::view::containers::parse_id;
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::collections::HashSet;

use super::{From, Writer};

impl Writer<'_, '_> {
    /// The keys of `subject` in the result, as `from` holds them.
    pub(super) fn keys_from(&mut self, subject: usize, from: From) -> Option<Cow<'_, Entity>> {
        let held = &self.subjects.all[subject];
        let (entity, motion) = match from {
            From::Side(who, motion) => (self.subjects.in_file(who, subject)?, motion),
            From::Base(motion) => (self.subjects.entity(None, subject)?, motion),
        };
        // A group stands nowhere itself.
        if motion.is_still() || !matches!(held.any(), ObjectId::Entity(_)) {
            return Some(Cow::Borrowed(entity));
        }
        let keys = self.carrier.keys(entity, &motion);
        self.written(subject, keys).map(Cow::Owned)
    }

    /// Each object of `ours` the result keeps, with what it takes from
    /// `theirs`, where it stands in the file.
    pub(super) fn write_held(&mut self) -> Result<(), String> {
        for subject in 0..self.subjects.all.len() {
            let held = self.subjects.all[subject];
            let Some(node) = self.nodes[subject].filter(|_| self.is_present(subject)) else {
                continue;
            };
            if let ObjectId::Brush(_) = held.any() {
                if let Some((brush, false)) = self.brush(subject) {
                    self.run.hold_brush(node, &brush)?;
                }
                continue;
            }
            for (key, value) in self.changed_keys(subject) {
                match value {
                    Some(value) => self.run.set_key(node, &key, &value)?,
                    None => self.run.unset_key(node, &key)?,
                };
            }
            if let ObjectId::Group(_) = held.any() {
                self.write_placement(subject, node)?;
                if self.takes_link(subject) {
                    self.write_link(subject, node)?;
                }
            }
        }
        Ok(())
    }

    /// The keys the result holds otherwise than `ours`, those of the tree
    /// aside.
    fn changed_keys(&mut self, subject: usize) -> Vec<(String, Option<String>)> {
        let held = self.subjects.all[subject];
        let take = &self.plan.takes[subject].theirs.keys;
        let alike = self.alike(subject);
        let as_ours = matches!(alike, From::Side(Who::Ours, _));
        if take.is_empty() && as_ours && self.carry(Who::Ours, subject).is_still() {
            return Vec::new();
        }
        let Some(there) = self.subjects.in_file(Who::Ours, subject) else {
            return Vec::new();
        };
        // What the sides hold otherwise, as the merge compares them.
        let apart = match (
            self.subjects.entity(Some(Who::Ours), subject),
            self.subjects.entity(Some(Who::Theirs), subject),
        ) {
            (Some(a), Some(b)) => crate::map::three_way::keys::differing(a, b),
            _ => BTreeSet::new(),
        };
        let take = self.plan.takes[subject].theirs.keys.clone();
        let of_ours = apart.iter().filter(|key| !take.contains(*key));
        let of_ours: Vec<&str> = of_ours.map(String::as_str).collect();
        let of_theirs: Vec<&str> = match held.of(Who::Theirs) {
            Some(_) => take.iter().map(String::as_str).collect(),
            None => Vec::new(),
        };
        let Some(alike) = self.keys_from(subject, alike).map(Cow::into_owned) else {
            return Vec::new();
        };
        let mut read = |who: Who, used: &[&str]| {
            if used.is_empty() {
                return Some(alike.clone());
            }
            // A carry writes no other, and one that fails says nothing of them.
            if !used
                .iter()
                .any(|key| *key == "origin" || is_facing_key(key))
            {
                return self.subjects.in_file(who, subject).cloned();
            }
            let from = self.side(who, subject);
            self.keys_from(subject, from).map(Cow::into_owned)
        };
        let ours = read(Who::Ours, &of_ours);
        let (Some(ours), Some(theirs)) = (ours, read(Who::Theirs, &of_theirs)) else {
            return Vec::new();
        };
        let names: BTreeSet<&str> = [there, &alike, &ours, &theirs]
            .into_iter()
            .flat_map(|entity| &entity.properties)
            .map(|(key, _)| key.as_str())
            .filter(|key| !is_tree(key))
            .collect();
        let mut changes = Vec::new();
        for key in names {
            let from = match (take.contains(key), apart.contains(key)) {
                (true, _) => &theirs,
                (_, true) => &ours,
                _ => &alike,
            };
            let value = from.property(key);
            if value != there.property(key) {
                changes.push((key.to_string(), value.map(str::to_string)));
            }
        }
        changes
    }

    pub(super) fn write_placement(&mut self, subject: usize, node: NodeId) -> Result<(), String> {
        let text = |who: Option<Who>| {
            let entity = match who {
                Some(who) => self.subjects.in_file(who, subject),
                None => self.subjects.entity(None, subject),
            };
            entity.map(|entity| entity.property(TRANSFORMATION_KEY).map(str::to_string))
        };
        let (base, ours, theirs) = (text(None), text(Some(Who::Ours)), text(Some(Who::Theirs)));
        let [of_ours, of_theirs] = Who::BOTH.map(|who| self.carry(who, subject));
        let there = theirs.is_some() && of_theirs.is_still();
        let takes = match self.named_instance_by(subject) {
            Some(who) => who == Who::Theirs,
            None if of_ours.is_still() => there && base.is_some() && base == ours && theirs != ours,
            None => there,
        };
        let carry = match takes {
            true => of_theirs,
            false => of_ours,
        };
        if takes {
            match theirs.flatten() {
                Some(text) => self.run.set_key(node, TRANSFORMATION_KEY, &text)?,
                None => self.run.unset_key(node, TRANSFORMATION_KEY)?,
            };
        }
        if !takes || !carry.is_still() {
            let moved = self.run.transform_group(node, &carry);
            self.written(subject, moved);
        }
        Ok(())
    }

    /// Whose name a group takes that the sides name otherwise, one of them as
    /// an instance. Its placement then says where that prefab's pivot is.
    fn named_instance_by(&self, subject: usize) -> Option<Who> {
        let name = |who: Who| {
            let entity = self.subjects.in_file(who, subject)?;
            entity.property(TB_NAME_KEY)
        };
        let names = [name(Who::Ours)?, name(Who::Theirs)?];
        let is_instance = |name: &str| InstanceName::read(name).is_some();
        if names[0] == names[1] || !names.into_iter().any(is_instance) {
            return None;
        }
        let is_theirs = self.plan.takes[subject].theirs.keys.contains(TB_NAME_KEY);
        Some(if is_theirs { Who::Theirs } else { Who::Ours })
    }

    /// Put a group taken from `theirs` on its link, by the id the result has
    /// for it.
    pub(super) fn write_link(&mut self, subject: usize, node: NodeId) -> Result<(), String> {
        let entity = self.subjects.in_file(Who::Theirs, subject);
        let text = entity.and_then(|entity| entity.property(LINK_KEY));
        let (Some(text), Some(link)) = (text, self.subjects.link(Some(Who::Theirs), subject))
        else {
            if self
                .run
                .entity(node)
                .is_some_and(|held| held.property(LINK_KEY).is_some())
            {
                self.run.unset_key(node, LINK_KEY)?;
            }
            return Ok(());
        };
        // One group the result has on it already names it.
        let named = (0..self.subjects.all.len()).find_map(|other| {
            let held = self.nodes[other].filter(|&held| held != node && self.is_present(other))?;
            let on = match self.takes_link(other) {
                true => return None,
                false => self.subjects.link(Some(Who::Ours), other)?,
            };
            let id = self.run.entity(held)?.property(LINK_KEY)?;
            (on == link).then(|| id.to_string())
        });
        let id = match named.or_else(|| self.taken_links.get(&link).cloned()) {
            Some(id) => id,
            None if !self.ids.holds(text) => text.to_string(),
            None => self.ids.link(),
        };
        self.ids.hold(&id);
        self.run.set_key(node, LINK_KEY, &id)?;
        self.taken_links.insert(link, id);
        Ok(())
    }

    /// Whether a group is on a link that `ours` does not have it on.
    fn takes_link(&self, subject: usize) -> bool {
        let link = |who: Who| self.subjects.link(Some(who), subject);
        self.subjects.all[subject].of(Who::Ours).is_none()
            || self.plan.takes[subject].theirs.link && link(Who::Ours) != link(Who::Theirs)
    }

    /// Count the ids `theirs` gave what it added that nothing in `ours`
    /// holds: those stand, and a new one must miss them too.
    pub(super) fn keep_free_ids(&mut self, added: &[(usize, usize)]) {
        let ours = self.run.doc.entities.iter();
        let held: HashSet<u64> = ours
            .flat_map(|entity| [ID_KEY, GROUP_KEY, LAYER_KEY].map(|key| entity.property(key)))
            .flatten()
            .filter_map(parse_id)
            .collect();
        for &(_, subject) in added {
            let entity = self.subjects.in_file(Who::Theirs, subject);
            let id = entity.and_then(|entity| parse_id(entity.property(ID_KEY)?));
            if let Some(id) = id.filter(|id| !held.contains(id)) {
                self.ids.hold_id(id);
                self.kept_ids.insert(subject);
            }
        }
    }

    /// The ids of an added object.
    pub(super) fn write_ids(&mut self, subject: usize, node: NodeId) -> Result<(), String> {
        let object = self.subjects.all[subject].any();
        if matches!(object, ObjectId::Group(_) | ObjectId::Layer(_))
            && !self.kept_ids.contains(&subject)
        {
            let what = match object {
                ObjectId::Group(_) => "added group",
                _ => "added layer",
            };
            let id = self.ids.next(what)?;
            self.run.set_key(node, ID_KEY, &id.to_string())?;
        }
        match object {
            ObjectId::Group(_) => {
                self.write_link(subject, node)?;
                let carry = self.carry(Who::Theirs, subject);
                let moved = self.run.transform_group(node, &carry);
                self.written(subject, moved);
            }
            ObjectId::Layer(_) => {
                self.run.unset_key(node, SORT_INDEX_KEY)?;
                // It has none itself, which would end the count.
                let waits = |id: NodeId| self.waiting_layers.contains(&id) || id == node;
                let index = next_sort_index(&View::of(&self.run.doc), |layer| !waits(layer));
                self.waiting_layers.remove(&node);
                if let Some(index) = index {
                    self.run.set_key(node, SORT_INDEX_KEY, &index.to_string())?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
