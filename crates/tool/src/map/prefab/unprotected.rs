//! The keys by which an instance differs from its prefab, or from another
//! instance, that are no parameters: each makes it read as edited, until the
//! prefab protects the key.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::{BTreeMap, BTreeSet};

use super::pairs::{Pairs, Side};
use super::refused::LABEL;
use super::{NAMED, some_of};
use crate::map::edit::facing::is_facing_key;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::view::ObjectId;

/// Whether `key` may be an instance's own to give: none that says what the
/// entity is, where it stands or faces, or that the tool reads.
pub(crate) fn is_plain(key: &str) -> bool {
    !(key == "classname"
        || key == "origin"
        || key == LABEL
        || key.starts_with("_tb_")
        || is_facing_key(key))
}

/// By entity of one side, the keys it does not protect and its counterparts
/// hold otherwise.
#[derive(Debug, Default)]
pub(crate) struct Unprotected(BTreeMap<usize, BTreeSet<String>>);

impl Unprotected {
    /// Take in what sets `held` apart from `own`, whose entities protect the
    /// keys `protects` gives. Nothing of one that may stand for another.
    pub(crate) fn add(
        &mut self,
        own: &Side<'_, '_>,
        held: &Side<'_, '_>,
        protects: &dyn Fn(usize) -> Vec<String>,
    ) {
        let pairs = Pairs::of(own, held);
        for (&a, &b) in &pairs.entities {
            let in_doubt = pairs.unsettled.iter().any(|set| set.ours.contains(&a));
            if in_doubt || pairs.unsure.contains(&a) {
                continue;
            }
            let (ours, theirs) = (own.contents.view.entity(a), held.contents.view.entity(b));
            let keys = ours.properties.iter().chain(&theirs.properties);
            let differ = keys
                .map(|(key, _)| key)
                .filter(|key| is_plain(key) && ours.property(key) != theirs.property(key));
            let mut differ: BTreeSet<String> = differ.cloned().collect();
            if differ.is_empty() {
                continue;
            }
            let protected = protects(a);
            differ.retain(|key| !protected.contains(key));
            if !differ.is_empty() {
                self.0.entry(a).or_default().extend(differ);
            }
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn each(&self) -> impl Iterator<Item = (usize, &str)> {
        let keys = self.0.iter();
        keys.flat_map(|(&entity, keys)| keys.iter().map(move |key| (entity, key.as_str())))
    }

    /// The keys, each with its entity as `index` names it.
    pub(crate) fn listed(&self, index: &Index<'_>) -> String {
        let named = |(entity, key): (usize, &str)| {
            format!(
                "`{key}` of {}",
                index.shell_descriptor(ObjectId::Entity(entity))
            )
        };
        some_of(&self.each().map(named).collect::<Vec<_>>())
    }

    /// The commands that make parameters of the first keys in the prefab's
    /// file, the map `index` reads and a command names `file`.
    pub(crate) fn commands(&self, index: &Index<'_>, file: &str) -> String {
        let file = shell_word(file);
        let mut commands = Vec::new();
        let mut labelled = BTreeSet::new();
        for (entity, key) in self.each().take(NAMED) {
            let named = index.shell_descriptor(ObjectId::Entity(entity));
            let label = index
                .view
                .entity(entity)
                .property(LABEL)
                .unwrap_or_default();
            if label.trim().is_empty() && labelled.insert(entity) {
                commands.push(format!("`set {file} {named} label=<name>`"));
            }
            commands.push(format!("`protect {file} {named} {}`", shell_word(key)));
        }
        commands.join(", then ")
    }
}
