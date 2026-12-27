//! The warning on an edit inside a prefab instance: the prefab does not hold
//! it, and what keeps it.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use super::super::Opening;
use super::super::chain::Lineage;
use super::placed::Placed;
use super::steps::{Steps, address};
use crate::map::document::{Entity, NodeId};
use crate::map::edit::facing::is_facing_key;
use crate::map::edit::ops::TRANSFORMATION_KEY;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::prefab::{
    Changes, InstanceLink, LABEL, Library, State, holds_instance, instance_links_with,
    protected_keys,
};
use crate::map::view::{ObjectId, View};

/// How many keys a warning gives the steps for.
const KEYS_NAMED: usize = 3;

/// The run, as the chain ends it.
pub(in crate::map::verbs::edit) struct Run<'r> {
    pub(in crate::map::verbs::edit) first: &'r Opening,
    pub(in crate::map::verbs::edit) before: &'r Index<'r>,
    pub(in crate::map::verbs::edit) after: &'r Index<'r>,
    pub(in crate::map::verbs::edit) copied: &'r Lineage,
    pub(in crate::map::verbs::edit) placed: &'r Placed,
    /// The entities and groups the run's own words named.
    pub(in crate::map::verbs::edit) chosen: &'r HashSet<NodeId>,
}

/// The maps the run found its instances in: the one it read, and for each
/// instance it placed the one that holds that alone.
struct Then<'r> {
    run: &'r Run<'r>,
    views: Vec<&'r View<'r>>,
    entities: HashMap<NodeId, &'r Entity>,
}

/// A group of one of those maps, by the map's place among them.
#[derive(Clone, Copy)]
struct Earlier {
    view: usize,
    group: usize,
}

/// An instance the edit left other than it was.
struct Touched {
    /// The group now, and the one it was, or is a copy of.
    group: usize,
    earlier: Earlier,
    /// The entities it holds, file order: each stands for those at its place
    /// in the other copies.
    entities: Vec<usize>,
}

/// A key the edit left otherwise on an entity that does not protect it.
struct KeyEdit {
    /// The entity's place among those of its copy.
    place: usize,
    key: String,
    /// What each copy it changed in held; `None` where it had none.
    was: BTreeMap<usize, Option<String>>,
    /// The copies whose value it is, by their place among those touched. The
    /// others took it for their link.
    owners: Vec<usize>,
}

/// One warning a link of instances the edit left other than their prefab.
pub(in crate::map::verbs::edit) fn warnings(run: &Run<'_>) -> Vec<String> {
    let after = &run.after.view;
    if !holds_instance(after) {
        return Vec::new();
    }
    let placed: Vec<View<'_>> = run.placed.views().collect();
    let views: Vec<&View<'_>> = std::iter::once(&run.before.view).chain(&placed).collect();
    let entities = views.iter().flat_map(|view| &view.document.entities);
    let before = Then {
        run,
        entities: entities.map(|entity| (entity.id, entity)).collect(),
        views,
    };
    let path = Path::new(before.file());
    let definitions = &run.first.definitions;
    let then: Vec<_> = before.views.iter().map(|view| members(view)).collect();
    let now = members(after);
    let stood = before.groups();
    let changes = Changes::new(path, definitions);
    // Each group that holds something else now, by the one it was.
    let mut touched = BTreeMap::new();
    for (group, held) in &now {
        let earlier = before.stood(marker(after, *group), |id| stood.get(&id).copied());
        if let Some(earlier) = earlier
            && !alike(&then[earlier.view][&earlier.group], held)
        {
            touched.insert(*group, earlier);
        }
    }
    let links = instance_links_with(run.after, path, definitions, &|group| {
        touched.contains_key(&group)
    });
    links
        .iter()
        .filter(|link| matches!(link.state, State::Edited | State::NoUsablePrefab))
        .filter_map(|link| {
            let copies = link.copies.iter().filter_map(|copy| {
                let (group, earlier) = (copy.group, *touched.get(&copy.group)?);
                let was = before.views[earlier.view];
                let differs = changes.differ(was, earlier.group, after, group);
                differs.then(|| Touched {
                    group,
                    earlier,
                    entities: entities_in(after, group),
                })
            });
            let copies: Vec<Touched> = copies.collect();
            (!copies.is_empty()).then(|| before.warning(link, &copies))
        })
        .collect()
}

impl<'r> Then<'r> {
    fn file(&self) -> &str {
        &self.run.first.input.typed
    }

    /// Every group, by its own entity.
    fn groups(&self) -> HashMap<NodeId, Earlier> {
        let views = self.views.iter().enumerate();
        let groups = views.flat_map(|(at, view)| {
            (0..view.groups.len())
                .map(move |group| (marker(view, group), Earlier { view: at, group }))
        });
        groups.collect()
    }

    /// What `find` finds for `node`, or for what the run copied it from.
    fn stood<T>(&self, node: NodeId, find: impl Fn(NodeId) -> Option<T>) -> Option<T> {
        let mut nodes = std::iter::once(node).chain(self.run.copied.sources(node));
        nodes.find_map(find)
    }

    fn entity(&self, node: NodeId) -> Option<&'r Entity> {
        self.stood(node, |id| self.entities.get(&id).copied())
    }

    fn named(&self, group: usize) -> String {
        let named = self.run.after.shell_descriptor(ObjectId::Group(group));
        named.into_owned()
    }

    fn warning(&self, link: &InstanceLink, copies: &[Touched]) -> String {
        let prefab = &link.prefab;
        let map = shell_word(self.file());
        let keys = self.key_edits(copies);
        // The instance the author works in: what a step works on is there.
        let own = keys.iter().filter_map(|edit| edit.owners.first()).min();
        let own = own.copied().or_else(|| self.chosen_in(copies).next());
        let own = own.unwrap_or(0);
        let Touched { group, earlier, .. } = copies[own];
        let named = self.named(group);
        let path = Library::of_map(Path::new(self.file())).shown(prefab);
        let edit = format!("warning: {named} is an instance of prefab `{prefab}`, and {path}");
        if link.state == State::NoUsablePrefab {
            return format!(
                "{edit} cannot be used, so this edit stays in this map alone; `check {map}` says \
                 how to keep it"
            );
        }
        if self.state_before(earlier) == Some(State::Outdated) {
            return format!(
                "{edit} does not hold this edit. It has changed since the instance was made, so \
                 no `extract --overwrite` would save the edit: put it back, run `update-prefabs \
                 {prefab} {map}`, then make it again"
            );
        }
        if !link.saves(group) {
            return format!(
                "{edit} does not hold this edit; `check {map}` says how to keep what the instance \
                 holds"
            );
        }
        let others = copies.iter().filter(|copy| copy.group != group);
        let others: Vec<String> = others.map(|copy| self.named(copy.group)).collect();
        let others = match others.is_empty() {
            true => String::new(),
            false => format!(", which its linked copies took too ({})", others.join(", ")),
        };
        let marks = self.marks_left(link, copies);
        let save = format!("`extract {map} {named} --overwrite`");
        let mut message = format!(
            "{edit} does not hold this edit{others}. {marks}{save} saves it there, and \
             `update-prefabs {prefab} <maps>` then gives it to every instance"
        );
        if !keys.is_empty() {
            let alone = keys.iter().all(|edit| edit.owners == [own]);
            let whose = match alone {
                true => "a value of this instance's own",
                false => "values of these instances' own",
            };
            message.push_str(&format!(
                ". For {whose}: {}, then that `extract` and `update-prefabs`",
                self.own_values(&keys, copies)
            ));
        }
        message
    }

    /// The state the instance `earlier` had before the edit.
    fn state_before(&self, earlier: Earlier) -> Option<State> {
        if earlier.view > 0 {
            return Some(State::Current);
        }
        let Run { first, before, .. } = self.run;
        let path = Path::new(self.file());
        let links = instance_links_with(before, path, &first.definitions, &|group| {
            group == earlier.group
        });
        links.first().map(|link| link.state)
    }

    /// The copies the run's words named something of.
    fn chosen_in(&self, copies: &[Touched]) -> impl Iterator<Item = usize> {
        let view = &self.run.after.view;
        let chosen = |object| {
            let node = view.node_of(object);
            node.is_some_and(|node| self.run.chosen.contains(&node))
        };
        let named = |copy: &Touched| {
            let groups = (0..view.groups.len()).filter(|&group| {
                let inside = self.run.after.contains(copy.group, ObjectId::Group(group));
                group == copy.group || inside
            });
            let entities = copy.entities.iter().map(|&at| ObjectId::Entity(at));
            groups.map(ObjectId::Group).chain(entities).any(chosen)
        };
        let named: Vec<usize> = (0..copies.len()).filter(|&at| named(&copies[at])).collect();
        named.into_iter()
    }

    /// The steps that make each of `keys` the own of the copies that own it,
    /// and give the others what they held.
    fn own_values(&self, keys: &[KeyEdit], copies: &[Touched]) -> String {
        let (named, rest) = keys.split_at(keys.len().min(KEYS_NAMED));
        let mut steps = Steps::new(&self.run.first.definitions);
        let mut labels: BTreeMap<usize, String> = BTreeMap::new();
        // One copy's mark, and one's label, holds for the link.
        for KeyEdit {
            place, key, owners, ..
        } in named
        {
            let at = copies[owners[0]].entities[*place];
            let label = steps.protect(self.run.after, self.file(), at, key);
            labels.extend(label.map(|label| (*place, label)));
        }
        for (at, copy) in copies.iter().enumerate() {
            for edit in named.iter().filter(|edit| !edit.owners.contains(&at)) {
                let Some(was) = edit.was.get(&at) else {
                    continue;
                };
                let label = labels.get(&edit.place).map(String::as_str);
                let entity = (copy.entities[edit.place], label);
                steps.give(
                    self.run.after,
                    self.file(),
                    entity,
                    &edit.key,
                    was.as_deref(),
                );
            }
        }
        if !rest.is_empty() {
            steps.push(format!("the same for {} more keys", rest.len()));
        }
        steps.text()
    }

    /// The `unprotect` for each key the edit took the mark off in one copy
    /// while another keeps it, which `extract` would give them all again.
    fn marks_left(&self, link: &InstanceLink, copies: &[Touched]) -> String {
        let view = &self.run.after.view;
        let every: Vec<Vec<usize>> = link
            .copies
            .iter()
            .map(|copy| entities_in(view, copy.group))
            .collect();
        let mut left: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
        for copy in copies {
            for (place, &at) in copy.entities.iter().enumerate() {
                for key in self.freed(at) {
                    let counterparts = every.iter().filter_map(|held| held.get(place));
                    let marked = counterparts
                        .copied()
                        .filter(|&at| protected_keys(view.entity(at)).contains(&key));
                    left.entry(key.clone()).or_default().extend(marked);
                }
            }
        }
        left.retain(|_, held| !held.is_empty());
        if left.is_empty() {
            return String::new();
        }
        let map = shell_word(self.file());
        let steps = left.iter().map(|(key, held)| {
            let named = held.iter().map(|&at| address(self.run.after, at, None));
            let named: Vec<String> = named.collect();
            let key = shell_word(key);
            format!("`unprotect {map} {} {key}`", named.join(" "))
        });
        let keys: Vec<String> = left.keys().map(|key| format!("`{key}`")).collect();
        format!(
            "Other copies on its link still protect {}, and a key any copy protects is a \
             parameter of the prefab: {} first takes that mark off for good. Then ",
            keys.join(" and "),
            steps.collect::<Vec<_>>().join(", ")
        )
    }

    /// The keys entity `at` protected before the edit and does not now.
    fn freed(&self, at: usize) -> Vec<String> {
        let entity = self.run.after.view.entity(at);
        let before = self.entity(entity.id);
        let mut keys = before.map(protected_keys).unwrap_or_default();
        let now = protected_keys(entity);
        keys.retain(|key| !now.contains(key));
        keys
    }

    /// The keys the edit changed in `copies`, but those protected, those it
    /// took the mark off, and those a motion of the whole instance turns.
    fn key_edits(&self, copies: &[Touched]) -> Vec<KeyEdit> {
        let now = &self.run.after.view;
        let placed = |view: &View<'_>, group: usize| {
            let entity = &view.document.entities[view.groups[group].source];
            entity.property(TRANSFORMATION_KEY).map(str::to_string)
        };
        let moved = |Touched { group, earlier, .. }: &Touched| {
            placed(self.views[earlier.view], earlier.group) != placed(now, *group)
        };
        // By the entity's place and the key, what each copy held.
        let mut changed: BTreeMap<(usize, &str), BTreeMap<usize, Option<String>>> = BTreeMap::new();
        for (copy, touched) in copies.iter().enumerate() {
            let moved = moved(touched);
            for (place, &at) in touched.entities.iter().enumerate() {
                let entity = now.entity(at);
                let Some(before) = self.entity(entity.id) else {
                    continue;
                };
                let mut own = protected_keys(entity);
                own.extend(self.freed(at));
                let both = before.properties.iter().chain(&entity.properties);
                let keys: BTreeSet<&str> = both.map(|(key, _)| key.as_str()).collect();
                for key in keys {
                    let known = key == "origin"
                        || key == LABEL
                        || key.starts_with("_tb_")
                        || moved && is_facing_key(key)
                        || own.iter().any(|held| held == key);
                    if !known && before.property(key) != entity.property(key) {
                        let was = before.property(key).map(str::to_string);
                        changed.entry((place, key)).or_default().insert(copy, was);
                    }
                }
            }
        }
        let anywhere: Vec<usize> = self.chosen_in(copies).collect();
        let edits = changed.into_iter().map(|((place, key), was)| {
            let changed = |copy: &usize| was.contains_key(copy);
            let chosen = |copy: &usize| {
                let entity = now.entity(copies[*copy].entities[place]);
                self.run.chosen.contains(&entity.id)
            };
            let mut owners: Vec<usize> = was.keys().copied().filter(chosen).collect();
            if owners.is_empty() {
                owners = anywhere.iter().copied().filter(changed).collect();
            }
            if owners.is_empty() {
                owners.extend(was.keys().next());
            }
            KeyEdit {
                place,
                key: key.to_string(),
                owners,
                was,
            }
        });
        edits.collect()
    }
}

/// The entities group `group` holds at any depth, file order.
fn entities_in(view: &View<'_>, group: usize) -> Vec<usize> {
    let held = |&at: &usize| {
        let mut around = view.enclosing_groups(ObjectId::Entity(at));
        around.any(|held| held == group)
    };
    (0..view.entities.len()).filter(held).collect()
}

/// The entity that is group `group`.
fn marker(view: &View<'_>, group: usize) -> NodeId {
    view.document.entities[view.groups[group].source].id
}

/// What each group holds, at any depth, itself first.
fn members<'d>(view: &View<'d>) -> BTreeMap<usize, Vec<&'d Entity>> {
    let entities = &view.document.entities;
    let mut held: BTreeMap<usize, Vec<&Entity>> = BTreeMap::new();
    for (at, group) in view.groups.iter().enumerate() {
        held.entry(at).or_default().push(&entities[group.source]);
        for around in view.enclosing_groups(ObjectId::Group(at)) {
            held.entry(around)
                .or_default()
                .push(&entities[group.source]);
        }
    }
    for at in 0..view.entities.len() {
        for around in view.enclosing_groups(ObjectId::Entity(at)) {
            held.entry(around).or_default().push(view.entity(at));
        }
    }
    held
}

fn alike(then: &[&Entity], now: &[&Entity]) -> bool {
    let entity = |(then, now): (&&Entity, &&Entity)| {
        then.id == now.id
            && then.properties == now.properties
            && then.brushes.len() == now.brushes.len()
            && then
                .brushes
                .iter()
                .zip(&now.brushes)
                .all(|(then, now)| then.shares_block(now) || then.same_faces(now))
    };
    then.len() == now.len() && then.iter().zip(now).all(entity)
}
