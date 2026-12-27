//! The warning on an edit inside a prefab instance: the prefab does not hold
//! it, and what keeps it.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::super::Opening;
use super::protect::label_scope;
use crate::map::document::{Entity, NodeId};
use crate::map::edit::facing::is_facing_key;
use crate::map::edit::ops::TRANSFORMATION_KEY;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::prefab::{
    Changes, InstanceLink, LABEL, Library, State, holds_instance, instance_links_with,
    label_wanted, protected_keys,
};
use crate::map::view::{ObjectId, View};

/// How many keys a warning gives the steps for.
const KEYS_NAMED: usize = 3;

/// The maps an edit started from and ended in.
struct Edited<'m> {
    file: &'m str,
    before: &'m Index<'m>,
    after: &'m Index<'m>,
    library: Library,
}

/// A key the edit left otherwise on an entity that does not protect it.
struct KeyEdit {
    /// The entity, as the map now holds it.
    entity: usize,
    key: String,
    /// `None` where it had none.
    was: Option<String>,
}

/// One warning a link of instances the edit left other than their prefab.
pub(in crate::map::verbs::edit) fn warnings(
    first: &Opening,
    before: &Index<'_>,
    after: &Index<'_>,
) -> Vec<String> {
    if !holds_instance(&after.view) {
        return Vec::new();
    }
    let file = first.input.typed.as_str();
    let path = Path::new(file);
    let then = members(&before.view);
    let now = members(&after.view);
    let changes = Changes::new(path, &first.definitions);
    // Each group the map held before that holds something else now.
    let mut touched = BTreeMap::new();
    for (group, held) in &now {
        let id = marker(&after.view, *group);
        let earlier = (0..before.view.groups.len()).find(|&at| marker(&before.view, at) == id);
        if let Some(earlier) = earlier
            && !alike(&then[&earlier], held)
        {
            touched.insert(*group, earlier);
        }
    }
    let links = instance_links_with(after, path, &first.definitions, &|group| {
        touched.contains_key(&group)
    });
    let edited = Edited {
        file,
        before,
        after,
        library: Library::of_map(path),
    };
    links
        .iter()
        .filter(|link| matches!(link.state, State::Edited | State::NoUsablePrefab))
        .filter_map(|link| {
            let copies = link.copies.iter().filter_map(|copy| {
                let earlier = *touched.get(&copy.group)?;
                let differs = changes.differ(&before.view, earlier, &after.view, copy.group);
                differs.then_some((copy.group, earlier))
            });
            let copies: Vec<(usize, usize)> = copies.collect();
            let &(_, earlier) = copies.first()?;
            let stood =
                instance_links_with(before, path, &first.definitions, &|group| group == earlier);
            let stood = stood.first().map(|link| link.state);
            Some(edited.warning(link, &copies, stood))
        })
        .collect()
}

impl Edited<'_> {
    /// `copies` are the groups the edit changed, each now and before.
    fn warning(
        &self,
        link: &InstanceLink,
        copies: &[(usize, usize)],
        stood: Option<State>,
    ) -> String {
        let prefab = &link.prefab;
        let map = shell_word(self.file);
        let (group, earlier) = copies[0];
        let named = self.after.shell_descriptor(ObjectId::Group(group));
        let path = self.library.shown(prefab);
        let edit = format!("warning: {named} is an instance of prefab `{prefab}`, and {path}");
        if link.state == State::NoUsablePrefab {
            return format!(
                "{edit} cannot be used, so this edit stays in this map alone; `check {map}` says \
                 how to keep it"
            );
        }
        if stood == Some(State::Outdated) {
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
        let others = match copies.len() - 1 {
            0 => String::new(),
            _ => {
                let others = copies[1..].iter().map(|&(group, _)| {
                    let named = self.after.shell_descriptor(ObjectId::Group(group));
                    named.into_owned()
                });
                let others: Vec<String> = others.collect();
                format!(", which its linked copies took too ({})", others.join(", "))
            }
        };
        let save = format!("`extract {map} {named} --overwrite`");
        let mut message = format!(
            "{edit} does not hold this edit{others}. {save} saves it there, and `update-prefabs \
             {prefab} <maps>` then gives it to every instance"
        );
        let keys = self.key_edits(group, earlier);
        if !keys.is_empty() {
            let own = self.own_values(&map, &keys, &copies[1..]);
            message.push_str(&format!(
                ". For a value of this instance's own: {own}, then that `extract` and \
                 `update-prefabs`"
            ));
        }
        message
    }

    /// The steps that make each of `keys` this copy's own, and give the
    /// `others` on its link what they held.
    fn own_values(&self, map: &str, keys: &[KeyEdit], others: &[(usize, usize)]) -> String {
        let mut steps: Vec<String> = Vec::new();
        let mut labelled = BTreeSet::new();
        for edit in &keys[..keys.len().min(KEYS_NAMED)] {
            let KeyEdit { entity, key, .. } = edit;
            let named = self.after.shell_descriptor(ObjectId::Entity(*entity));
            let scope = label_scope(self.after, self.file, *entity);
            if label_wanted(self.after, self.file, *entity, &[key], &scope).is_some()
                && labelled.insert(*entity)
            {
                steps.push(format!(
                    "`set {map} {named} {LABEL}=<name>`, a name nothing else in it has"
                ));
            }
            steps.push(format!("`protect {map} {named} {}`", shell_word(key)));
        }
        for &(group, earlier) in others {
            let put_back = self.key_edits(group, earlier);
            for KeyEdit { entity, key, was } in put_back.iter().take(KEYS_NAMED) {
                let named = self.after.shell_descriptor(ObjectId::Entity(*entity));
                steps.push(match was {
                    Some(was) => {
                        let word = format!("{key}={was}");
                        format!("`set {map} {named} {}`", shell_word(&word))
                    }
                    None => format!("`unset {map} {named} {}`", shell_word(key)),
                });
            }
        }
        if keys.len() > KEYS_NAMED {
            steps.push(format!(
                "the same for {} more keys",
                keys.len() - KEYS_NAMED
            ));
        }
        steps.join(", ")
    }

    /// The keys the edit changed in `group`, which was `earlier`, but those
    /// protected and those a motion of the whole instance turns.
    fn key_edits(&self, group: usize, earlier: usize) -> Vec<KeyEdit> {
        let (then, now) = (&self.before.view, &self.after.view);
        let placed = |view: &View<'_>, group: usize| {
            let entity = &view.document.entities[view.groups[group].source];
            entity.property(TRANSFORMATION_KEY).map(str::to_string)
        };
        let moved = placed(then, earlier) != placed(now, group);
        let by_id = then.document.entities_by_id();
        let mut edits = Vec::new();
        for at in 0..now.entities.len() {
            let mut around = now.enclosing_groups(ObjectId::Entity(at));
            if !around.any(|held| held == group) {
                continue;
            }
            let entity = now.entity(at);
            let Some(before) = by_id.get(entity.id) else {
                continue;
            };
            let protected = protected_keys(entity);
            let both = before.properties.iter().chain(&entity.properties);
            let keys: BTreeSet<&str> = both.map(|(key, _)| key.as_str()).collect();
            for key in keys {
                let own = key == "origin" || key == LABEL || key.starts_with("_tb_");
                let turned = moved && is_facing_key(key);
                let known = own || turned || protected.iter().any(|held| held == key);
                if !known && before.property(key) != entity.property(key) {
                    edits.push(KeyEdit {
                        entity: at,
                        key: key.to_string(),
                        was: before.property(key).map(str::to_string),
                    });
                }
            }
        }
        edits
    }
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
