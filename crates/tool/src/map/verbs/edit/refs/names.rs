//! Entities by the address the reader of a message finds them at.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::borrow::Cow;
use std::collections::HashMap;

use super::Loss;
use super::settled::Settled;
use crate::map::document::{Entity, NodeId};
use crate::map::edit::report::objects;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::references::{Id, Reach, is_needed};
use crate::map::verbs::edit::redirects::listed;
use crate::map::view::ObjectId;

/// The first map's addresses where it holds an entity, since a refusal
/// writes nothing, else the last one's.
pub(super) struct Names<'j> {
    before: &'j Index<'j>,
    after: &'j Index<'j>,
    read: HashMap<NodeId, ObjectId>,
    now: HashMap<NodeId, ObjectId>,
}

impl<'j> Names<'j> {
    pub(super) fn new(before: &'j Index<'j>, after: &'j Index<'j>) -> Self {
        Self {
            before,
            after,
            read: objects(&before.view),
            now: objects(&after.view),
        }
    }

    fn known(&self, id: NodeId) -> Option<String> {
        let read = self.read.get(&id);
        let read = read.map(|&object| self.before.shell_descriptor(object));
        read.or_else(|| {
            let now = self.now.get(&id);
            now.map(|&object| self.after.shell_descriptor(object))
        })
        .map(Cow::into_owned)
    }

    pub(super) fn of(&self, id: NodeId) -> String {
        self.known(id).unwrap_or_else(|| "an entity".to_string())
    }

    /// The groups around `node` in the first map, the innermost first.
    pub(super) fn around_read(&self, node: NodeId) -> Vec<NodeId> {
        groups_around(self.before, self.read.get(&node))
    }

    pub(super) fn around_now(&self, node: NodeId) -> Vec<NodeId> {
        groups_around(self.after, self.now.get(&node))
    }

    /// Each of `owners` once, one no map here holds as the edit read it.
    pub(super) fn owners<'o>(
        &self,
        owners: impl Iterator<Item = &'o (NodeId, String)>,
    ) -> Vec<String> {
        let mut named: Vec<String> = Vec::new();
        for (id, then) in owners {
            let read = self.read.get(id);
            let owner = read.map_or_else(
                || then.clone(),
                |&object| self.before.shell_descriptor(object).into_owned(),
            );
            if !named.contains(&owner) {
                named.push(owner);
            }
        }
        named
    }

    /// The reference `id`, by the key of `from`, and what it comes to.
    pub(super) fn reference(
        &self,
        settled: &Settled,
        from: Option<&Entity>,
        id: &Id,
        reach: &Reach,
    ) -> String {
        let value = from.and_then(|from| from.property(&id.key));
        let value = value.unwrap_or(&id.token);
        let finds = match reach {
            Reach::Missing => String::new(),
            Reach::All(found) if found.is_empty() => String::new(),
            Reach::One(_) | Reach::All(_) => {
                let found = listed(reach.targets(), |node| self.of(node));
                format!("; it now finds {found}")
            }
            Reach::Several(found) => format!(
                "; it now finds {} equally close: {}",
                found.len(),
                listed(found, |node| self.of(node))
            ),
            Reach::OtherCopy(found) => format!(
                "; the closest left, {}, is in another copy of its group",
                self.of(*found)
            ),
        };
        let mover = id.mover.map_or_else(String::new, |mover| {
            format!(", a node of {}", self.of(mover))
        });
        let rewritten = settled
            .rewritten(id)
            .map_or_else(String::new, |was| format!(", `{was}` before --with-refs"));
        format!(
            "{}: {} = {value}{rewritten}{mover}{finds}",
            self.of(id.from),
            id.key
        )
    }

    /// The command that gives the reference `id` the name `loss` left in its
    /// token's stead, or takes the token out. A key the compiler wants a name
    /// in goes with its entity alone.
    pub(super) fn mend(&self, entity: Option<&Entity>, loss: &Loss, id: &Id) -> String {
        let value = entity.and_then(|from| from.property(&id.key));
        let renamed = loss.renamed_to();
        let value = value.unwrap_or(&id.token);
        let value = if value.trim() == id.token {
            renamed.unwrap_or_default().to_string()
        } else {
            let tokens = value.split_whitespace();
            let tokens = tokens.filter_map(|token| match token == id.token {
                true => renamed,
                false => Some(token),
            });
            tokens.collect::<Vec<_>>().join(" ")
        };
        let (from, key) = (self.of(id.from), &id.key);
        let needed = entity.is_some_and(|entity| is_needed(entity, key));
        match value.is_empty() {
            true if needed => format!(
                "`set {from} {key}=<another>` with one the map still holds (`{}` needs a `{key}`, \
                 so else `remove {from}`)",
                entity.map_or("", |entity| entity.classname())
            ),
            true => format!("`unset {from} {key}`"),
            false => format!("`set {from} {}`", shell_word(&format!("{key}={value}"))),
        }
    }
}

fn groups_around(index: &Index<'_>, object: Option<&ObjectId>) -> Vec<NodeId> {
    let view = &index.view;
    let groups = object.into_iter();
    let groups = groups.flat_map(|&object| view.enclosing_groups(object));
    groups
        .filter_map(|group| view.node_of(ObjectId::Group(group)))
        .collect()
}
