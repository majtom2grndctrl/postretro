//! What each reference first reached, held through a run's edits: a
//! reference that `--with-refs` rewrote is still the one it was, and a copy
//! goes by what its source reached.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashMap;

use super::Rewrites;
use crate::map::document::{Document, NodeId};
use crate::map::query::refs::holds_token;
use crate::map::references::{Id, Reach, Reference, References};

/// One reference as it was before any edit of the run rewrote it.
#[derive(Clone)]
struct First {
    /// What it was known by; several where `--with-refs` gave tags of one
    /// key the same new one.
    origins: Vec<Id>,
    /// Each name or tag it has stated.
    said: Vec<String>,
    /// What it reached in the map as read, or once a line gave it a target.
    reach: Reach,
}

impl First {
    fn of(held: &Reference) -> Self {
        Self {
            origins: vec![held.id.clone()],
            said: vec![held.id.token.clone()],
            reach: held.reach.clone(),
        }
    }

    /// Take `other`, which states the same tag from now on.
    fn join(&mut self, other: Self) {
        self.origins.extend(other.origins);
        self.said.extend(other.said);
        let mut all = [self.reach.targets(), other.reach.targets()].concat();
        all.sort_unstable();
        all.dedup();
        self.reach = Reach::All(all);
    }
}

/// Every reference of a run's maps, by what it is known by now.
pub(in crate::map::verbs::edit) struct Settled(HashMap<Id, First>);

impl Settled {
    pub(in crate::map::verbs::edit) fn of(first: &References) -> Self {
        let first = first.iter();
        Self(
            first
                .map(|held| (held.id.clone(), First::of(held)))
                .collect(),
        )
    }

    /// Take one more edit, which read `before`, rewrote `rewrites`, made each
    /// of `copied` a copy of another, and left the references `now`.
    pub(in crate::map::verbs::edit) fn take(
        &mut self,
        before: &Document,
        rewrites: &Rewrites,
        copied: &HashMap<NodeId, NodeId>,
        now: &References,
    ) {
        self.rewrite(before, rewrites);
        for held in now.iter() {
            if !self.0.contains_key(&held.id) {
                let source = self.source(&held.id, copied).cloned();
                let first = source.unwrap_or_else(|| First::of(held));
                self.0.insert(held.id.clone(), first);
            }
            // What dangled and now finds something was given it.
            if let Some(first) = self.0.get_mut(&held.id)
                && is_nothing(&first.reach)
                && !held.reach.targets().is_empty()
            {
                first.reach = held.reach.clone();
            }
        }
    }

    /// Know each reference `rewrites` names by its new token too. The old one
    /// stays known, for an author who puts it back.
    fn rewrite(&mut self, before: &Document, rewrites: &Rewrites) {
        if rewrites.is_empty() {
            return;
        }
        let mut renamed: HashMap<Id, First> = HashMap::new();
        for (id, first) in &self.0 {
            let Some(token) = rewrites.of(id) else {
                continue;
            };
            let mut first = first.clone();
            first.said.push(token.clone());
            let id = Id {
                token: token.clone(),
                ..id.clone()
            };
            match renamed.get_mut(&id) {
                Some(held) => held.join(first),
                None => drop(renamed.insert(id, first)),
            }
        }
        for (id, mut first) in renamed {
            // A tag the key stated beside the old one was a reference too.
            let from = before.entity_position(id.from);
            let value = from.and_then(|at| before.entities[at].property(&id.key));
            if value.is_some_and(|value| holds_token(value, &id.token))
                && let Some(held) = self.0.get(&id)
            {
                first.join(held.clone());
            }
            self.0.insert(id, first);
        }
    }

    /// The reference that `id`, on one of `copied`, is a copy of.
    fn source(&self, id: &Id, copied: &HashMap<NodeId, NodeId>) -> Option<&First> {
        let sources = |node: NodeId| {
            std::iter::successors(copied.get(&node).copied(), |node| copied.get(node).copied())
        };
        sources(id.from).find_map(|from| {
            let movers = id.mover.into_iter();
            let movers = movers.flat_map(|mover| std::iter::once(mover).chain(sources(mover)));
            let mut movers = movers.map(Some).chain(id.mover.is_none().then_some(None));
            movers.find_map(|mover| {
                self.0.get(&Id {
                    from,
                    mover,
                    ..id.clone()
                })
            })
        })
    }

    /// What `id` first reached, or for a copy what its source did.
    pub(in crate::map::verbs::edit) fn reach(&self, id: &Id) -> Option<&Reach> {
        self.0.get(id).map(|first| &first.reach)
    }

    /// What `id` was known by before the run rewrote it, for a copy as its
    /// source was.
    pub(super) fn origins<'s>(&'s self, id: &'s Id) -> &'s [Id] {
        let first = self.0.get(id);
        first.map_or(std::slice::from_ref(id), |first| &first.origins)
    }

    /// Whether `id` states `token`, or did before a rewrite.
    pub(super) fn said(&self, id: &Id, token: &str) -> bool {
        let first = self.0.get(id);
        id.token == token || first.is_some_and(|first| first.said.iter().any(|said| said == token))
    }

    /// What `id` stated before `--with-refs` rewrote it, where it did.
    pub(in crate::map::verbs::edit) fn rewritten(&self, id: &Id) -> Option<&str> {
        let mut origins = self.0.get(id)?.origins.iter();
        let origin = origins.find(|origin| origin.token != id.token)?;
        Some(&origin.token)
    }
}

pub(super) fn is_nothing(reach: &Reach) -> bool {
    match reach {
        Reach::Missing => true,
        Reach::All(targets) => targets.is_empty(),
        Reach::One(_) | Reach::Several(_) | Reach::OtherCopy(_) => false,
    }
}
