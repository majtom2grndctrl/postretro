//! What the result adds, takes out and holds elsewhere.
//!
//! See: context/lib/build_pipeline.md §Merge

use super::Writer;
use crate::map::document::Entity;
use crate::map::document::NodeId;
use crate::map::three_way::subject::Who;
use crate::map::view::ObjectId;
use crate::map::view::containers::GROUP_KEY;
use crate::map::view::containers::ID_KEY;
use crate::map::view::containers::LAYER_KEY;
use std::collections::HashMap;
use std::collections::HashSet;

impl Writer<'_, '_> {
    /// What only `theirs` holds, each after the last thing its container
    /// holds, in the order `theirs` has them.
    pub(super) fn add_entities(&mut self) -> Result<(), String> {
        let index = self.subjects.side(Who::Theirs).file;
        let mut added: Vec<(usize, usize)> = (0..self.subjects.all.len())
            .filter(|&at| self.is_present(at) && self.nodes[at].is_none())
            .filter_map(|at| {
                let object = self.subjects.all[at].of(Who::Theirs)?;
                let kept = !matches!(object, ObjectId::Brush(_) | ObjectId::Layer(0));
                kept.then(|| (index.file_order(object).0, at))
            })
            .collect();
        added.sort_unstable();
        self.keep_free_ids(&added);
        for &(_, subject) in &added {
            let Some(keys) = self.keys_from(subject, self.alike(subject)) else {
                continue;
            };
            let mut bare = keys.into_owned();
            if !bare.brushes.is_empty() {
                let all = vec![true; bare.brushes.len()];
                bare.edit().remove_brushes(&all);
            }
            let entity = self.run.doc.copy_entity(&bare);
            let node = entity.id;
            self.nodes[subject] = Some(node);
            if let ObjectId::Layer(_) = self.subjects.all[subject].any() {
                self.waiting_layers.insert(node);
            }
            self.run.insert_entity(usize::MAX, entity);
        }
        for &(_, subject) in &added {
            if let Some(node) = self.nodes[subject] {
                self.write_ids(subject, node)?;
            }
        }
        // What holds one may stand after it in the file.
        for &(_, subject) in &added {
            if let Some(node) = self.nodes[subject] {
                self.write_home(subject, node)?;
            }
        }
        self.order(&added);
        Ok(())
    }

    /// The keys that name the group or layer that holds `subject`.
    pub(super) fn write_home(&mut self, subject: usize, node: NodeId) -> Result<(), String> {
        let home = self.home(subject);
        let id = home.and_then(|home| {
            let entity = self.run.entity(self.nodes[home]?)?;
            entity.property(ID_KEY).map(str::to_string)
        });
        let in_group =
            home.is_some_and(|home| matches!(self.subjects.all[home].any(), ObjectId::Group(_)));
        let wanted = match in_group {
            true => [(GROUP_KEY, id), (LAYER_KEY, None)],
            false => [(GROUP_KEY, None), (LAYER_KEY, id)],
        };
        for (key, value) in wanted {
            let entity = self.run.entity(node).ok_or("an added object is gone")?;
            if entity.property(key) == value.as_deref() {
                continue;
            }
            match value {
                Some(value) => self.run.set_key(node, key, &value)?,
                None => self.run.unset_key(node, key)?,
            };
        }
        Ok(())
    }

    fn order(&mut self, added: &[(usize, usize)]) {
        if added.is_empty() {
            return;
        }
        let places: HashMap<NodeId, usize> = self
            .run
            .doc
            .entities
            .iter()
            .enumerate()
            .map(|(at, entity)| (entity.id, at))
            .collect();
        // Per container, the last entity of `ours` in it, itself included.
        let mut last: HashMap<usize, usize> = HashMap::new();
        let waiting: HashSet<usize> = added.iter().map(|&(_, subject)| subject).collect();
        for subject in 0..self.subjects.all.len() {
            let held = self.nodes[subject].and_then(|node| places.get(&node));
            let Some(&place) = held.filter(|_| !waiting.contains(&subject)) else {
                continue;
            };
            if !self.is_present(subject) {
                continue;
            }
            let mut at = Some(subject);
            while let Some(held) = at {
                let last = last.entry(held).or_default();
                *last = place.max(*last);
                at = self.home(held);
            }
        }
        let world = self.run.doc.entities.iter();
        let world = world.take_while(|entity| entity.classname() != "worldspawn");
        let world = world.count();
        let anchor = |subject: usize| {
            let mut at = self.home(subject);
            while let Some(home) = at {
                if let Some(&place) = last.get(&home) {
                    return place;
                }
                at = self.home(home);
            }
            match self.subjects.all[subject].any() {
                ObjectId::Layer(_) | ObjectId::Worldspawn => usize::MAX - 1,
                _ => world,
            }
        };
        let mut ranks: HashMap<NodeId, (usize, usize)> = HashMap::new();
        for (order, &(_, subject)) in added.iter().enumerate() {
            if let Some(node) = self.nodes[subject] {
                ranks.insert(node, (anchor(subject), order + 1));
            }
        }
        self.run.reorder(|entities| {
            let mut ranked: Vec<((usize, usize), Entity)> = entities
                .into_iter()
                .enumerate()
                .map(|(at, entity)| (ranks.get(&entity.id).copied().unwrap_or((at, 0)), entity))
                .collect();
            ranked.sort_by_key(|(rank, _)| *rank);
            ranked.into_iter().map(|(_, entity)| entity).collect()
        });
    }

    /// The entity node a brush stands in.
    fn holder(&self, subject: usize) -> Result<NodeId, String> {
        let home = self.home(subject);
        let held = home.and_then(|home| match self.subjects.all[home].any() {
            ObjectId::Layer(0) => None,
            _ => self.nodes[home],
        });
        let world = || {
            let mut entities = self.run.doc.entities.iter();
            let world = entities.find(|entity| entity.classname() == "worldspawn");
            world.map(|entity| entity.id)
        };
        held.or_else(world)
            .ok_or_else(|| "neither side has a worldspawn for its brushes".to_string())
    }

    pub(super) fn add_brushes(&mut self) -> Result<(), String> {
        let index = self.subjects.side(Who::Theirs).file;
        let mut added: Vec<((usize, usize, usize), usize)> = (0..self.subjects.all.len())
            .filter(|&at| self.is_present(at) && self.nodes[at].is_none())
            .filter_map(|at| {
                let object = self.subjects.all[at].of(Who::Theirs)?;
                matches!(object, ObjectId::Brush(_)).then(|| (index.file_order(object), at))
            })
            .collect();
        added.sort_unstable();
        for (_, subject) in added {
            if let Some((brush, _)) = self.brush(subject) {
                let holder = self.holder(subject)?;
                self.nodes[subject] = Some(self.run.copy_brush(holder, &brush)?);
            }
        }
        Ok(())
    }

    /// Put what `ours` holds elsewhere where `theirs` put it.
    pub(super) fn place_held(&mut self) -> Result<(), String> {
        for subject in 0..self.subjects.all.len() {
            let held = self.subjects.all[subject];
            let (Some(node), Some(object)) = (self.nodes[subject], held.of(Who::Ours)) else {
                continue;
            };
            if !self.is_present(subject)
                || self.home(subject) == self.subjects.home(Who::Ours, subject)
            {
                continue;
            }
            match object {
                ObjectId::Brush(_) => {
                    let holder = self.holder(subject)?;
                    self.run.move_brush(node, holder)?;
                }
                ObjectId::Entity(_) | ObjectId::Group(_) => self.write_home(subject, node)?,
                _ => {}
            }
        }
        Ok(())
    }

    pub(super) fn remove(&mut self) -> Result<(), String> {
        let gone: Vec<usize> = (0..self.subjects.all.len())
            .filter(|&at| !self.is_present(at) && self.nodes[at].is_some())
            .collect();
        for brushes in [true, false] {
            for &subject in &gone {
                let node = self.nodes[subject].expect("only those with a node");
                match self.subjects.all[subject].any() {
                    ObjectId::Brush(_) if brushes => self.run.remove_brush(node)?,
                    ObjectId::Brush(_) => {}
                    _ if !brushes => self.run.remove_entity(node)?,
                    _ => {}
                }
            }
        }
        for subject in gone {
            self.nodes[subject] = None;
        }
        Ok(())
    }
}
