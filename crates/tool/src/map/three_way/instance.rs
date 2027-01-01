//! An instance of a prefab as one unit. Two versions of one prefab are two
//! bodies, and merged brush by brush they would leave parts of both.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::Maps;
use super::keys;
use super::motion::{STILL, alike};
use super::plan::{Conflicts, Fault, Take, changed, whole};
use super::subject::{Subjects, Who};
use crate::map::document::{Document, Entity};
use crate::map::fgd::Definitions;
use crate::map::index::{Index, LABEL_KEY};
use crate::map::prefab::{InstanceName, Reads, is_as_named, protected_keys};
use crate::map::protected::PROTECTED;
use crate::map::query::diff::textures::{Lookup, TextureSizes};
use crate::map::view::ObjectId;
use crate::map::view::containers::TB_NAME_KEY;

/// An instance that the two sides brought to different versions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Updated {
    pub(super) group: usize,
    pub(crate) prefab: String,
    /// The side whose version the result holds.
    pub(crate) body: Who,
}

/// An instance whose body one side gives.
struct Unit {
    group: usize,
    /// It and all it holds in any of the maps.
    subjects: Vec<usize>,
    /// The side whose version the result holds.
    body: Who,
    /// What the saved prefab gives each protected key, by the label of the
    /// entity that has it.
    given: HashMap<(String, String), Option<String>>,
}

#[derive(Default)]
pub(super) struct Instances {
    units: Vec<Unit>,
    /// Each object in one of them.
    held: BTreeSet<usize>,
    /// Instances not as their names say, which both sides changed unlike.
    apart: Vec<(Vec<usize>, Fault)>,
    pub(super) updated: Vec<Updated>,
}

/// What reading instances takes beside the maps.
pub(super) struct Library<'l> {
    definitions: &'l Definitions,
    sizes: &'l TextureSizes,
    /// A prefab as it is saved.
    saved: &'l dyn Fn(&str) -> Option<Document>,
}

impl<'l> Library<'l> {
    pub(super) fn of(maps: &Maps<'l>) -> Self {
        Self {
            definitions: maps.definitions,
            sizes: maps.sizes,
            saved: maps.prefab,
        }
    }

    pub(super) fn read<T>(&self, ask: impl FnOnce(&Reads<'_>) -> T) -> T {
        ask(&Reads {
            definitions: self.definitions,
            wraps: &|texture: &str| self.sizes.wraps(texture),
        })
    }
}

impl Instances {
    pub(super) fn of(subjects: &Subjects<'_>, library: &Library<'_>) -> Self {
        let mut instances = Self::default();
        let maps = [
            subjects.base.index,
            subjects.side(Who::Ours).file,
            subjects.side(Who::Theirs).file,
        ];
        let mut saved: HashMap<String, Option<Document>> = HashMap::new();
        for (group, held) in subjects.all.iter().enumerate() {
            let at = [held.base(), held.of(Who::Ours), held.of(Who::Theirs)];
            let [
                Some(ObjectId::Group(a)),
                Some(ObjectId::Group(b)),
                Some(ObjectId::Group(c)),
            ] = at
            else {
                continue;
            };
            let at = [a, b, c];
            let names = [0, 1, 2].map(|map| named(maps[map], at[map]));
            let [Some(base), Some(ours), Some(theirs)] = names else {
                continue;
            };
            if base.prefab != ours.prefab
                || base.prefab != theirs.prefab
                || instances.holds_part(group)
            {
                continue;
            }
            let within = all_in(subjects, group);
            let changes = Who::BOTH.map(|who| within.iter().any(|&at| changed(subjects, who, at)));
            if changes != [true, true] {
                continue;
            }
            let prefab = base.prefab.clone();
            let present = saved
                .entry(prefab.clone())
                .or_insert_with(|| (library.saved)(&prefab));
            let is_sound = (0..3).all(|map| {
                library.read(|reads| is_as_named(&maps[map].view, at[map], present.as_ref(), reads))
            });
            if !is_sound {
                if !are_alike(subjects, &within) {
                    let missing = missing(maps, at, library);
                    instances.apart.push((within, Fault::Edited { missing }));
                }
                continue;
            }
            if base.stamp == ours.stamp && base.stamp == theirs.stamp {
                continue;
            }
            if ours.stamp != base.stamp && theirs.stamp != base.stamp && ours.stamp != theirs.stamp
            {
                instances.updated.push(Updated {
                    group,
                    prefab,
                    body: Who::Ours,
                });
            }
            instances.held.extend(&within);
            instances.units.push(Unit {
                group,
                subjects: within,
                body: match ours.stamp == base.stamp {
                    true => Who::Theirs,
                    false => Who::Ours,
                },
                given: present.as_ref().map(given).unwrap_or_default(),
            });
        }
        instances
    }

    /// Whether an instance whose body comes whole holds `subject`.
    pub(super) fn holds_part(&self, subject: usize) -> bool {
        self.held.contains(&subject)
    }

    /// What each unit holds, its group first.
    pub(super) fn into_units(self) -> Vec<Vec<usize>> {
        self.units.into_iter().map(|unit| unit.subjects).collect()
    }

    /// Whether the version taken settles what `fault` says of `subject`. The
    /// place, link and home of an instance itself merge as those of a group.
    pub(super) fn settles(&self, subject: usize, fault: &Fault) -> bool {
        let is_instance = self.units.iter().any(|unit| unit.group == subject);
        match is_instance {
            true => *fault == Fault::Key(TB_NAME_KEY.to_string()),
            false => self.holds_part(subject),
        }
    }

    /// Put each body in `takes`, with the values of the other side in it.
    pub(super) fn settle(
        &self,
        subjects: &Subjects<'_>,
        takes: &mut [Take],
        conflicts: &mut Conflicts,
    ) {
        for (within, fault) in &self.apart {
            conflicts.fault(within[0], fault.clone());
            for &at in &within[1..] {
                conflicts.join(within[0], at);
            }
        }
        for unit in &self.units {
            let mut faults: BTreeMap<usize, Vec<Fault>> = BTreeMap::new();
            for &at in &unit.subjects {
                if at == unit.group {
                    let keys = &mut takes[at].theirs.keys;
                    match unit.body {
                        Who::Ours => keys.remove(TB_NAME_KEY),
                        Who::Theirs => keys.insert(TB_NAME_KEY.to_string()),
                    };
                    continue;
                }
                takes[at] = whole(subjects, unit.body, at);
                for (key, settled) in values(subjects, unit, at) {
                    match (settled, unit.body) {
                        (Value::Taken, Who::Ours) => {
                            takes[at].theirs.keys.insert(key);
                        }
                        (Value::Taken, Who::Theirs) => {
                            takes[at].theirs.keys.remove(&key);
                        }
                        (Value::Apart, _) => {
                            faults.entry(at).or_default().push(Fault::Key(key));
                        }
                        (Value::NoPlace, who) => {
                            let fault = Fault::Value(who.other(), key);
                            faults.entry(at).or_default().push(fault);
                        }
                    }
                }
            }
            if faults.is_empty() {
                continue;
            }
            for (at, faults) in faults {
                for fault in faults {
                    conflicts.fault(at, fault);
                }
            }
            for &at in &unit.subjects {
                conflicts.join(unit.group, at);
            }
        }
    }
}

enum Value {
    /// It lands in the body.
    Taken,
    /// Both sides gave it, each another.
    Apart,
    /// The body has nothing that protects it.
    NoPlace,
}

fn given(prefab: &Document) -> HashMap<(String, String), Option<String>> {
    let labelled = prefab.entities.iter().filter_map(|entity| {
        let label = entity.property(LABEL_KEY)?;
        Some((entity, label))
    });
    labelled
        .flat_map(|(entity, label)| {
            protected_keys(entity).into_iter().map(move |key| {
                let value = entity.property(&key).map(str::to_string);
                ((label.to_string(), key), value)
            })
        })
        .collect()
}

/// The values the side that does not give the body set in `subject`.
fn values(subjects: &Subjects<'_>, unit: &Unit, subject: usize) -> Vec<(String, Value)> {
    let body = unit.body;
    let Some(other) = subjects.entity(Some(body.other()), subject) else {
        return Vec::new();
    };
    let base = subjects.entity(None, subject);
    let kept = subjects.entity(Some(body), subject);
    let protects = |entity: &Entity, key: &String| protected_keys(entity).contains(key);
    let label = other.property(LABEL_KEY).unwrap_or_default();
    let mut found = Vec::new();
    // No version tells of a key of an editor's own.
    let is_own = |key: &&str| key.starts_with("_tb_") && !keys::is_tree(key) && *key != PROTECTED;
    let own: BTreeSet<String> = match subjects.all[subject].any() {
        ObjectId::Entity(_) => {
            let held = base.into_iter().chain([other]);
            let keys = held.flat_map(|held| held.properties.iter().map(|(key, _)| key.as_str()));
            keys.filter(is_own).map(str::to_string).collect()
        }
        _ => BTreeSet::new(),
    };
    for key in protected_keys(other).into_iter().chain(own.clone()) {
        let value = other.property(&key);
        let was = match base.filter(|base| own.contains(&key) || protects(base, &key)) {
            Some(base) => base.property(&key),
            // The version brought it, with a value of its own.
            None => {
                let given = unit.given.get(&(label.to_string(), key.clone()));
                given.and_then(Option::as_deref)
            }
        };
        if value == was {
            continue;
        }
        let takes = |kept: &&Entity| own.contains(&key) || protects(kept, &key);
        let settled = match kept.filter(takes) {
            None if kept.is_some_and(|kept| kept.property(&key) == value) => continue,
            None => Value::NoPlace,
            Some(kept) if kept.property(&key) == value => continue,
            Some(kept) if kept.property(&key) == was => Value::Taken,
            Some(_) => Value::Apart,
        };
        found.push((key, settled));
    }
    found
}

fn named(index: &Index<'_>, group: usize) -> Option<InstanceName> {
    InstanceName::read(&index.view.groups[group].name)
}

/// `group` and all it holds in any of the maps, itself first.
fn all_in(subjects: &Subjects<'_>, group: usize) -> Vec<usize> {
    let held = (0..subjects.all.len()).filter(|&at| {
        subjects.was_in(at, group)
            || Who::BOTH
                .into_iter()
                .any(|who| subjects.is_in(who, at, group))
    });
    std::iter::once(group).chain(held).collect()
}

/// Whether the two sides made the same of each of `within`.
fn are_alike(subjects: &Subjects<'_>, within: &[usize]) -> bool {
    within.iter().all(|&at| {
        let held = &subjects.all[at];
        let [ours, theirs] = Who::BOTH;
        let entities = Who::BOTH.map(|who| subjects.entity(Some(who), at));
        held.of(ours).is_some() == held.of(theirs).is_some()
            && match entities {
                [Some(a), Some(b)] => keys::differing(a, b).is_empty(),
                _ => true,
            }
            && subjects.body(Some(ours), at) == subjects.body(Some(theirs), at)
            && subjects.home(ours, at) == subjects.home(theirs, at)
            && {
                let [a, b] = Who::BOTH.map(|who| subjects.motion(who, at).unwrap_or(STILL));
                !held.is_container() || alike(&a, &b)
            }
    })
}

/// The textures of the instance that have no file here, whose offsets then
/// tell nothing.
fn missing(maps: [&Index<'_>; 3], at: [usize; 3], library: &Library<'_>) -> Vec<String> {
    let mut found = BTreeSet::new();
    for (index, group) in maps.into_iter().zip(at) {
        let view = &index.view;
        for (number, brush) in view.brushes.iter().enumerate() {
            if !index.contains(group, ObjectId::Brush(number)) {
                continue;
            }
            let (entity, line) = brush.source;
            for face in &view.document.entities[entity].brushes[line].faces {
                let texture = face.surface.texture.as_str();
                if !matches!(library.sizes.lookup(texture), Lookup::Found(_)) {
                    found.insert(texture.to_string());
                }
            }
        }
    }
    found.into_iter().collect()
}
