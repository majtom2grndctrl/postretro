//! What an instance's protected values do to the references inside it: each
//! that reaches other members of the instance than it would with other values
//! there, the prefab's own above all, the values that do it, and what mends
//! them. References are looked up in the map, where an object outside can be
//! what a name finds.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

mod mends;

use std::collections::{BTreeMap, HashMap, HashSet};

use super::content::protected_keys;
use super::name::InstanceName;
use super::refused::LABEL;
use crate::map::document::{Document, Entity, NodeId};
use crate::map::edit::facing::is_facing_key;
use crate::map::fgd::Definitions;
use crate::map::references::{Id, POOL_CLASS, Reach, Reads, Reference, References, members};
use crate::map::view::{ObjectId, View};

pub(crate) use mends::{Mend, mends};

/// A protected value of an instance, and the one it is held against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Value {
    pub(crate) entity: NodeId,
    pub(crate) key: String,
    /// What the instance holds, `None` for no such key.
    pub(crate) held: Option<String>,
    pub(crate) other: Option<String>,
}

/// One instance, and those of its protected values that differ from what
/// they are held against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Held {
    /// The instance's own entity.
    pub(crate) marker: NodeId,
    pub(crate) values: Vec<Value>,
}

/// The protected keys of `entity` a lookup can read.
pub(crate) fn read_keys(entity: &Entity) -> Vec<String> {
    let mut keys = protected_keys(entity);
    keys.retain(|key| is_read(key));
    keys
}

/// Whether a lookup can read `key`: a place or a facing turns with the
/// instance, and is no part of any.
pub(crate) fn is_read(key: &str) -> bool {
    !(key == "origin"
        || key == "classname"
        || key == LABEL
        || key.starts_with("_tb_")
        || is_facing_key(key))
}

/// Each instance of `view`, by group, with the entities of its own that
/// protect a key a lookup can read. Of an instance inside another, the inner
/// one holds them.
pub(crate) fn protecting<'d>(view: &View<'d>) -> BTreeMap<usize, Vec<&'d Entity>> {
    let mut protecting: BTreeMap<usize, Vec<&Entity>> = BTreeMap::new();
    for at in 0..view.entities.len() {
        let entity = view.entity(at);
        if read_keys(entity).is_empty() {
            continue;
        }
        let mut around = view.enclosing_groups(ObjectId::Entity(at));
        let instance = around.find(|&group| InstanceName::read(&view.groups[group].name).is_some());
        if let Some(instance) = instance {
            protecting.entry(instance).or_default().push(entity);
        }
    }
    protecting
}

/// The entities of a prefab by the label an instance's are matched by.
pub(crate) struct Labelled<'d>(HashMap<&'d str, &'d Entity>);

impl<'d> Labelled<'d> {
    pub(crate) fn of(prefab: &View<'d>) -> Self {
        Self::among((0..prefab.entities.len()).map(|at| prefab.entity(at)))
    }

    /// Those of `entities`.
    pub(crate) fn among(entities: impl IntoIterator<Item = &'d Entity>) -> Self {
        let entities = entities.into_iter();
        let labelled = entities.filter_map(|entity| Some((label(entity)?, entity)));
        Self(labelled.collect())
    }

    /// The prefab's counterpart of `entity`.
    pub(crate) fn get(&self, entity: &Entity) -> Option<&'d Entity> {
        self.0.get(label(entity)?).copied()
    }
}

fn label(entity: &Entity) -> Option<&str> {
    let label = entity.property(LABEL)?;
    (!label.trim().is_empty()).then_some(label)
}

impl Held {
    /// The values of the instance `marker` that differ from the prefab's
    /// own, of its `entities` that protect a key.
    pub(crate) fn beside(marker: NodeId, entities: &[&Entity], prefab: &Labelled<'_>) -> Self {
        let values = entities.iter().filter_map(|entity| {
            let own = prefab.get(entity)?;
            Some(differing(entity, |key| own.property(key)))
        });
        Self {
            marker,
            values: values.flatten().collect(),
        }
    }
}

/// The protected values of `entity` that differ from `other`'s.
pub(crate) fn differing<'o>(
    entity: &Entity,
    other: impl Fn(&str) -> Option<&'o str>,
) -> Vec<Value> {
    let keys = read_keys(entity).into_iter();
    keys.filter_map(|key| {
        let (held, other) = (entity.property(&key), other(&key));
        (held != other).then(|| Value {
            entity: entity.id,
            held: held.map(str::to_string),
            other: other.map(str::to_string),
            key,
        })
    })
    .collect()
}

/// A reference inside an instance that reaches other members with the values
/// held than with the others in place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Changed {
    /// The instance, by its place among those compared.
    pub(crate) instance: usize,
    pub(crate) id: Id,
    pub(crate) reads: Reads,
    /// The members it reaches with the other values, and not with those held.
    pub(crate) lost: Vec<NodeId>,
    /// The members it reaches with those held alone.
    pub(crate) gained: Vec<NodeId>,
    /// All it comes to with those held, inside the instance or not.
    pub(crate) finds: Reach,
    /// Whether it reaches no member at all with the other values.
    pub(crate) anew: bool,
    /// Whether its own key is protected, so what it reaches is the
    /// instance's to give.
    pub(crate) given: bool,
}

impl Changed {
    /// Whether the tag it looks for cannot stay beside another: two pools
    /// that share one end the build, and an enemy with the tags of two pools
    /// could be taken by either.
    pub(crate) fn is_pools(&self, document: &Document) -> bool {
        let is_pool = |&node: &NodeId| {
            let at = document.entity_position(node);
            at.is_some_and(|at| document.entities[at].classname() == POOL_CLASS)
        };
        !self.lost.is_empty() && (self.reads == Reads::Member || self.lost.iter().any(is_pool))
    }
}

/// A reference protected values change, and those values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cut<'c> {
    pub(crate) changed: &'c Changed,
    pub(crate) causes: Vec<&'c Value>,
}

/// A map beside itself with other values in some of its instances.
pub(crate) struct Comparison<'c> {
    definitions: &'c Definitions,
    instances: &'c [Held],
    members: Vec<HashSet<NodeId>>,
    /// The instance around each member, the innermost.
    around: HashMap<NodeId, usize>,
    /// The map with the other values in place, and its references.
    other: Document,
    reaches: References,
    pub(crate) changed: Vec<Changed>,
}

impl<'c> Comparison<'c> {
    /// `now` holds the references of `document`, and `edited` tells those
    /// whose own key was given what they state. `None` where every instance
    /// holds the other values already, which takes no lookup to say.
    pub(crate) fn of(
        document: &Document,
        now: &References,
        instances: &'c [Held],
        definitions: &'c Definitions,
        edited: &dyn Fn(&Id) -> bool,
    ) -> Option<Self> {
        let values = || instances.iter().flat_map(|held| &held.values);
        values().next()?;
        let mut other = document.clone();
        put(
            &mut other,
            values().map(|value| (value, value.other.as_deref())),
        );
        let markers: Vec<NodeId> = instances.iter().map(|held| held.marker).collect();
        let members = members(document, &markers);
        let mut outermost: Vec<usize> = (0..members.len()).collect();
        outermost.sort_by_key(|&at| std::cmp::Reverse(members[at].len()));
        let mut around = HashMap::new();
        for at in outermost {
            around.extend(members[at].iter().map(|&member| (member, at)));
        }
        let mut comparison = Self {
            definitions,
            instances,
            members,
            around,
            reaches: References::of(&other, definitions),
            other,
            changed: Vec::new(),
        };
        comparison.changed = comparison.changes(document, now, edited);
        Some(comparison)
    }

    fn changes(
        &self,
        document: &Document,
        now: &References,
        edited: &dyn Fn(&Id) -> bool,
    ) -> Vec<Changed> {
        let by_id = document.entities_by_id();
        // A value can make a reference the other does not.
        let new = now
            .iter()
            .filter(|held| self.reaches.get(&held.id).is_none());
        let mut changed = Vec::new();
        for held in self.reaches.iter().chain(new) {
            let Some(&instance) = self.around.get(&held.id.from) else {
                continue;
            };
            // Only a script knows what a key found by text alone means.
            if held.reads.by_text() {
                continue;
            }
            let (was, is) = (self.reaches.get(&held.id), now.get(&held.id));
            // Of a mover its switch no longer drives, the switch's tag tells.
            if held.reads == Reads::Node && (was.is_none() || is.is_none()) {
                continue;
            }
            let entity = by_id.get(held.id.from);
            let given = entity.is_some_and(|entity| read_keys(entity).contains(&held.id.key));
            // An instance that gives a key anew says what it means by it.
            if given && self.differs(instance, held.id.from, &held.id.key) {
                continue;
            }
            let members = &self.members[instance];
            let within = |held: Option<&Reference>| {
                held.map(|held| held.within(members)).unwrap_or_default()
            };
            let (reached, reaches) = (within(was), within(is));
            // A tag nothing beside it had is for the rest of the map, and a
            // `checkpoint` no seam beside it has is a script's. One an edit
            // gave the key goes by the value held, which no other instance has.
            let one = held.reads.names_one() && held.reads != Reads::Seam;
            let anew = reached.is_empty();
            if anew && !one && !edited(&held.id) {
                continue;
            }
            let but = |all: &[NodeId], but: &[NodeId]| -> Vec<NodeId> {
                let all = all.iter().copied();
                all.filter(|node| !but.contains(node)).collect()
            };
            let (lost, gained) = (but(&reached, &reaches), but(&reaches, &reached));
            if lost.is_empty() && gained.is_empty() {
                continue;
            }
            changed.push(Changed {
                instance,
                id: held.id.clone(),
                reads: held.reads,
                lost,
                gained,
                finds: is.map_or(Reach::Missing, |held| held.reach.clone()),
                anew,
                given,
            });
        }
        changed
    }

    fn differs(&self, instance: usize, entity: NodeId, key: &str) -> bool {
        let mut values = self.instances[instance].values.iter();
        values.any(|value| value.entity == entity && value.key == key)
    }

    /// Whether `id`, of the `references` of a map with these instances,
    /// reaches a member of its own.
    pub(crate) fn reaches_beside(&self, references: &References, id: &Id) -> bool {
        let members = self.around.get(&id.from).map(|&at| &self.members[at]);
        let held = references.get(id).zip(members);
        held.is_some_and(|(held, members)| !held.within(members).is_empty())
    }

    /// The references of `instance` its protected values change, and those
    /// that do: one that alone changes it, or where none does, all that
    /// differ. A reference whose own key is protected is not one, being the
    /// instance's to give. Takes a lookup of the map for each value.
    pub(crate) fn cuts(&self, instance: usize) -> Vec<Cut<'_>> {
        let changed = self.changed.iter();
        let mut cuts: Vec<Cut<'_>> = changed
            .filter(|changed| changed.instance == instance && !changed.given)
            .map(|changed| Cut {
                changed,
                causes: Vec::new(),
            })
            .collect();
        if cuts.is_empty() {
            return cuts;
        }
        let members = &self.members[instance];
        let values = &self.instances[instance].values;
        for value in values {
            let mut one = self.other.clone();
            put(&mut one, [(value, value.held.as_deref())].into_iter());
            let one = References::of(&one, self.definitions);
            for cut in &mut cuts {
                let within = |references: &References| {
                    let held = references.get(&cut.changed.id);
                    held.map(|held| held.within(members)).unwrap_or_default()
                };
                if within(&self.reaches) != within(&one) {
                    cut.causes.push(value);
                }
            }
        }
        for cut in cuts.iter_mut().filter(|cut| cut.causes.is_empty()) {
            cut.causes.extend(values);
        }
        cuts
    }
}

/// Put each value beside it in place in `document`.
fn put<'v>(document: &mut Document, values: impl Iterator<Item = (&'v Value, Option<&'v str>)>) {
    let mut by_entity: HashMap<NodeId, Vec<(&str, Option<&str>)>> = HashMap::new();
    for (value, text) in values {
        let of = by_entity.entry(value.entity).or_default();
        of.push((&value.key, text));
    }
    for entity in &mut document.entities {
        for (key, text) in by_entity.remove(&entity.id).unwrap_or_default() {
            match text {
                Some(text) => entity.edit().set_property(key, text),
                None => entity.edit().remove_property(key),
            };
        }
    }
}
