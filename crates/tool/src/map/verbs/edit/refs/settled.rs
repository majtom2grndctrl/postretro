//! What each reference reached in the map as read, held through a run's
//! edits: a reference that `--with-refs` rewrote is still the one it was, and
//! a copy goes by what its source reached.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashMap;

use super::{Did, Loss, Rewrites};
use crate::map::document::{Document, Entity, NodeId};
use crate::map::query::refs::holds_token;
use crate::map::references::{Id, Reach, Reads, Reference, References};

/// A reference as it stood before `--with-refs` rewrote it.
#[derive(Clone)]
struct Origin {
    id: Id,
    reach: Reach,
}

/// One reference of the run, by what it first was.
#[derive(Clone)]
pub(super) struct First {
    pub(super) reads: Reads,
    /// What it was known by; several where `--with-refs` gave tags of one key
    /// the same new one.
    origins: Vec<Origin>,
    /// Each name or tag it has stated.
    said: Vec<String>,
    /// What it reached in the map as read, or when a line made it.
    reach: Reach,
    /// What a line first gave one the run made that found nothing.
    given: Option<Reach>,
    /// Whether a line made it, and not as a copy of one the map held.
    pub(super) made: bool,
}

impl First {
    fn of(held: &Reference) -> Self {
        Self {
            reads: held.reads,
            origins: vec![Origin {
                id: held.id.clone(),
                reach: held.reach.clone(),
            }],
            said: vec![held.id.token.clone()],
            reach: held.reach.clone(),
            given: None,
            made: false,
        }
    }

    /// One that found nothing in the map as read.
    fn dangling(held: &Reference) -> Self {
        let mut first = Self::of(held);
        first.reaches(Reach::Missing);
        first
    }

    fn reaches(&mut self, reach: Reach) {
        for origin in &mut self.origins {
            origin.reach = reach.clone();
        }
        self.reach = reach;
    }

    /// Take `other`, which states the same tag from now on.
    fn join(&mut self, other: Self) {
        self.origins.extend(other.origins);
        self.said.extend(other.said);
        let mut all = [self.reach.targets(), other.reach.targets()].concat();
        all.sort_unstable();
        all.dedup();
        self.reach = Reach::All(all);
        self.made &= other.made;
    }

    pub(super) fn reach(&self) -> &Reach {
        &self.reach
    }

    /// What each reference it was made of reached, where it is several.
    pub(super) fn parts(&self) -> impl Iterator<Item = &[NodeId]> {
        let origins = self.origins.iter().filter(|_| self.origins.len() > 1);
        origins.map(|origin| origin.reach.targets())
    }

    /// Whether it states `token`, or did before a rewrite.
    pub(super) fn said(&self, token: &str) -> bool {
        self.said.iter().any(|said| said == token)
    }

    /// The same reference on a copy of its entity, where `held` is what it
    /// came to there: what its source reached, or the copies of that.
    fn copied(&self, held: Option<&Reference>, copied: &HashMap<NodeId, NodeId>) -> Self {
        let mut first = Self {
            given: None,
            ..self.clone()
        };
        let was = self.reach.targets();
        let own = |node: &NodeId| {
            was.contains(node) || copied.get(node).is_some_and(|source| was.contains(source))
        };
        let found = held.map_or(&[][..], |held| held.reach.targets());
        let found: Vec<NodeId> = found.iter().copied().filter(own).collect();
        match (&self.reach, &found[..]) {
            (_, []) => {}
            (Reach::One(_), [found, ..]) => first.reaches(Reach::One(*found)),
            _ => first.reaches(Reach::All(found)),
        }
        first
    }
}

/// Every reference of a run's maps, by what it is known by now.
#[derive(Clone)]
pub(in crate::map::verbs::edit) struct Settled {
    refs: HashMap<Id, First>,
    /// By entity, each name and tag an edit took off it and the one it has in
    /// its stead by now; `None` where one was dropped.
    became: HashMap<NodeId, HashMap<String, Option<String>>>,
}

/// One edit of a run, and what it left.
pub(in crate::map::verbs::edit) struct Edit<'e> {
    /// The run's first map.
    pub(in crate::map::verbs::edit) first: &'e Document,
    /// The map the edit read.
    pub(in crate::map::verbs::edit) before: &'e Document,
    pub(in crate::map::verbs::edit) after: &'e Document,
    pub(in crate::map::verbs::edit) rewrites: &'e Rewrites,
    /// Each copy it made, with its source.
    pub(in crate::map::verbs::edit) copied: &'e HashMap<NodeId, NodeId>,
    pub(in crate::map::verbs::edit) losses: &'e [Loss],
    /// The references of `after`.
    pub(in crate::map::verbs::edit) now: &'e References,
}

impl Settled {
    pub(in crate::map::verbs::edit) fn of(first: &References) -> Self {
        let first = first.iter();
        let refs = first.map(|held| (held.id.clone(), First::of(held)));
        Self {
            refs: refs.collect(),
            became: HashMap::new(),
        }
    }

    /// Take one more edit.
    pub(in crate::map::verbs::edit) fn take(&mut self, edit: &Edit<'_>) {
        self.rewrite(edit.before, edit.rewrites);
        self.rename(edit.losses);
        let Edit { copied, now, .. } = *edit;
        let mut first_map = None;
        for held in now.iter() {
            if !self.refs.contains_key(&held.id) {
                let first = match self.source(&held.id, copied) {
                    Some(source) => source.copied(Some(held), copied),
                    None => {
                        let by_id = first_map.get_or_insert_with(|| edit.first.entities_by_id());
                        match states(by_id.get(held.id.from), &held.id) {
                            true => First::dangling(held),
                            false => First {
                                made: true,
                                ..First::of(held)
                            },
                        }
                    }
                };
                self.refs.insert(held.id.clone(), first);
            }
            // One of the map's own that dangled goes by no name in passing.
            if let Some(first) = self.refs.get_mut(&held.id)
                && first.made
                && first.given.is_none()
                && is_nothing(&first.reach)
                && !held.reach.targets().is_empty()
            {
                first.given = Some(held.reach.clone());
            }
        }
        self.copy_unfound(edit);
    }

    fn rename(&mut self, losses: &[Loss]) {
        for loss in losses.iter().filter(|loss| loss.did != Did::Took) {
            let new = loss.renamed_to().map(str::to_string);
            for (owner, _) in &loss.owners {
                let became = self.became.entry(*owner).or_default();
                let token = Some(loss.token.as_str());
                for now in became.values_mut().filter(|now| now.as_deref() == token) {
                    now.clone_from(&new);
                }
                became.insert(loss.token.clone(), new.clone());
            }
        }
    }

    /// Whether the edits so far gave `entity` the name or tag `new` in place
    /// of `old`.
    pub(super) fn renamed(&self, entity: NodeId, old: &str, new: &str) -> bool {
        let now = self.became.get(&entity).and_then(|became| became.get(old));
        now.is_some_and(|now| now.as_deref() == Some(new))
    }

    /// Know the copy of each reference found by text alone, which is none of
    /// the map's while nothing carries what it states.
    fn copy_unfound(&mut self, edit: &Edit<'_>) {
        if edit.copied.is_empty() {
            return;
        }
        let mut copies: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
        for (&copy, &source) in edit.copied {
            copies.entry(source).or_default().push(copy);
        }
        let by_id = edit.after.entities_by_id();
        let mut unfound = Vec::new();
        for (id, first) in self.refs.iter().filter(|(_, first)| first.reads.by_text()) {
            for &copy in copies.get(&id.from).into_iter().flatten() {
                let id = Id {
                    from: copy,
                    ..id.clone()
                };
                if !self.refs.contains_key(&id) && states(by_id.get(copy), &id) {
                    unfound.push((id, first.copied(None, edit.copied)));
                }
            }
        }
        self.refs.extend(unfound);
    }

    /// Know each reference `rewrites` names by its new token too. The old one
    /// stays known, for an author who puts it back.
    fn rewrite(&mut self, before: &Document, rewrites: &Rewrites) {
        if rewrites.is_empty() {
            return;
        }
        let by_id = before.entities_by_id();
        let mut renamed: HashMap<Id, First> = HashMap::new();
        for (id, first) in &self.refs {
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
            if states(by_id.get(id.from), &id)
                && let Some(held) = self.refs.get(&id)
            {
                first.join(held.clone());
            }
            self.refs.insert(id, first);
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
                self.refs.get(&Id {
                    from,
                    mover,
                    ..id.clone()
                })
            })
        })
    }

    /// Each reference `last` still states, in the order of its entities.
    pub(super) fn stated<'s>(&'s self, last: &'s Document) -> Vec<(&'s Id, &'s First)> {
        let by_id = last.entities_by_id();
        let stated = self.refs.iter();
        let mut stated: Vec<_> = stated
            .filter(|(id, _)| states(by_id.get(id.from), id))
            .collect();
        stated.sort_unstable_by_key(|(id, _)| (id.from, &id.key, &id.token, id.mover));
        stated
    }

    /// Whether a line made `id`, and not as a copy of one the map held.
    pub(in crate::map::verbs::edit) fn made(&self, id: &Id) -> bool {
        self.refs.get(id).is_some_and(|first| first.made)
    }

    /// What `id` reached in the map as read, or when a line made it; for a
    /// copy what its source did.
    pub(in crate::map::verbs::edit) fn reach(&self, id: &Id) -> Option<&Reach> {
        self.refs.get(id).map(|first| &first.reach)
    }

    /// What `id` goes by where `--with-refs` renames a target: what it
    /// reached first, or where a line made it, once one gave it a target.
    pub(in crate::map::verbs::edit) fn follows(&self, id: &Id) -> Option<&Reach> {
        let first = self.refs.get(id)?;
        Some(first.given.as_ref().unwrap_or(&first.reach))
    }

    /// What `id` stated before `--with-refs` rewrote it, where it did.
    pub(in crate::map::verbs::edit) fn rewritten(&self, id: &Id) -> Option<&str> {
        let mut origins = self.refs.get(id)?.origins.iter();
        let origin = origins.find(|origin| origin.id.token != id.token)?;
        Some(&origin.id.token)
    }
}

/// Whether `entity` holds the token of `id` by its key.
pub(super) fn states(entity: Option<&Entity>, id: &Id) -> bool {
    let value = entity.and_then(|entity| entity.property(&id.key));
    value.is_some_and(|value| holds_token(value, &id.token))
}

fn is_nothing(reach: &Reach) -> bool {
    match reach {
        Reach::Missing => true,
        Reach::All(targets) => targets.is_empty(),
        Reach::One(_) | Reach::Several(_) | Reach::OtherCopy(_) => false,
    }
}
