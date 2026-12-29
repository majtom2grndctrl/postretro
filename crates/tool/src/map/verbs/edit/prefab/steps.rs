//! The commands that make a key a prefab's parameter, or an instance's own to
//! give. Each runs as printed after those before it: what they rename is
//! addressed by its new name.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::{HashMap, HashSet};

use super::protect::{label_scope, undeclared};
use crate::map::document::NodeId;
use crate::map::fgd::Definitions;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::prefab::{LABEL, label_wanted};
use crate::map::view::ObjectId;

/// An object of one of the files the commands work on.
type Within = (String, NodeId);

pub(super) struct Steps<'s> {
    definitions: &'s Definitions,
    commands: Vec<String>,
    /// The label a command gave each entity.
    labels: HashMap<Within, String>,
    /// The groups a command parted from their links.
    unlinked: HashSet<Within>,
}

impl<'s> Steps<'s> {
    pub(super) fn new(definitions: &'s Definitions) -> Self {
        Self {
            definitions,
            commands: Vec::new(),
            labels: HashMap::new(),
            unlinked: HashSet::new(),
        }
    }

    pub(super) fn push(&mut self, command: String) {
        self.commands.push(command);
    }

    pub(super) fn text(&self) -> String {
        self.commands.join(", ")
    }

    /// Protect `key` on entity `at` of `index`, the map `file`: first with a
    /// label of its own where it has none, which this returns.
    pub(super) fn protect(
        &mut self,
        index: &Index<'_>,
        file: &str,
        at: usize,
        key: &str,
    ) -> Option<String> {
        let map = shell_word(file);
        let entity = index.view.entity(at);
        let within = |at: usize| (file.to_string(), index.view.entity(at).id);
        let own = within(at);
        if !self.labels.contains_key(&own) {
            let mut scope = label_scope(index, file, at);
            scope.retain(|&other| !self.labels.contains_key(&within(other)));
            if let Some(wanted) = label_wanted(index, file, at, &[key], &scope) {
                let named = index.shell_descriptor(ObjectId::Entity(at));
                let mut apart = Vec::new();
                for group in wanted.unlink {
                    let group = ObjectId::Group(group);
                    let node = index.view.node_of(group).expect("a group is a node");
                    if self.unlinked.insert((file.to_string(), node)) {
                        apart.push(index.shell_descriptor(group).into_owned());
                    }
                }
                if !apart.is_empty() {
                    self.push(format!("`unlink {map} {}`", apart.join(" ")));
                }
                let label = match self.labels.len() {
                    0 => "<name>".to_string(),
                    given => format!("<name{}>", given + 1),
                };
                self.push(format!(
                    "`set {map} {named} {LABEL}={label}{}`, a name nothing else in it has",
                    self.flag(index, at, LABEL)
                ));
                self.labels.insert(own.clone(), label);
            }
        }
        let label = self.labels.get(&own).cloned();
        let flag = match undeclared(&self.definitions.of_entity(entity), entity, key) {
            true => " --undeclared",
            false => "",
        };
        let named = address(index, at, label.as_deref());
        self.push(format!("`protect {map} {named} {}{flag}`", shell_word(key)));
        label
    }

    /// Give entity `at` the value `value` for `key`, or none. `label` is the
    /// one a command before gave it.
    pub(super) fn give(
        &mut self,
        index: &Index<'_>,
        file: &str,
        (at, label): (usize, Option<&str>),
        key: &str,
        value: Option<&str>,
    ) {
        let map = shell_word(file);
        let named = address(index, at, label);
        self.push(match value {
            Some(value) => {
                let word = format!("{key}={value}");
                let flag = self.flag(index, at, key);
                format!("`set {map} {named} {}{flag}`", shell_word(&word))
            }
            None => format!("`unset {map} {named} {}`", shell_word(key)),
        });
    }

    /// What `set` needs to write a key its class does not declare.
    fn flag(&self, index: &Index<'_>, at: usize, key: &str) -> &'static str {
        let class = self.definitions.of_entity(index.view.entity(at)).found;
        match class.is_some_and(|class| class.key(key).is_none()) {
            true => " --undeclared",
            false => "",
        }
    }
}

/// How a command addresses entity `at` once it has the label `given`: a
/// descriptor that goes by the old one names nothing then.
pub(super) fn address(index: &Index<'_>, at: usize, given: Option<&str>) -> String {
    let named = index.descriptor(ObjectId::Entity(at));
    let label = index.view.entity(at).property(LABEL).unwrap_or_default();
    let by_label = named.strip_suffix(&format!("{LABEL}:{label}"));
    match by_label.zip(given) {
        Some((before, given)) => shell_word(&format!("{before}{LABEL}:{given}")).into_owned(),
        None => shell_word(named).into_owned(),
    }
}
