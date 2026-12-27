//! The judgement on the protected values a run gave a prefab instance: none
//! may change what a reference inside the instance reaches. It is made once,
//! on the finished map, so a recipe can give a tag on one line and what names
//! it on the next.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

mod words;

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use super::super::Opening;
use super::super::chain::Lineage;
use crate::map::document::{ById, Entity, NodeId};
use crate::map::index::Index;
use crate::map::prefab::{
    Comparison, Cut, Held, InstanceName, Labelled, Library, Rebuilt, Source, Unusable, Value,
    differing, protecting,
};
use crate::map::query::refs::holds_token;
use crate::map::references::{Id, References};
use crate::map::view::View;
use words::Words;

/// What a run read and left.
pub(in crate::map::verbs::edit) struct Run<'r> {
    pub(in crate::map::verbs::edit) first: &'r Opening,
    pub(in crate::map::verbs::edit) before: &'r Index<'r>,
    pub(in crate::map::verbs::edit) after: &'r Index<'r>,
    /// Every reference of the first map, and of the last.
    pub(in crate::map::verbs::edit) read: &'r References,
    pub(in crate::map::verbs::edit) now: &'r References,
    /// What each copy the run made is a copy of.
    pub(in crate::map::verbs::edit) copied: &'r Lineage,
    /// The instances it updated from their prefabs.
    pub(in crate::map::verbs::edit) updated: &'r HashSet<NodeId>,
    /// The prefab it writes with the map, by name, as it will be.
    pub(in crate::map::verbs::edit) saved: Option<(&'r str, &'r Source)>,
}

#[derive(Default)]
pub(in crate::map::verbs::edit) struct Verdict {
    pub(in crate::map::verbs::edit) problems: Vec<String>,
    pub(in crate::map::verbs::edit) warnings: Vec<String>,
    /// The references the values decide, so no other rule judges them.
    pub(in crate::map::verbs::edit) judged: HashSet<Id>,
    /// Those of them a warning tells of.
    pub(in crate::map::verbs::edit) told: HashSet<Id>,
}

/// An instance the run placed or updated, or gave a protected value.
struct Given<'r> {
    group: usize,
    /// The instance's own entity.
    marker: NodeId,
    /// Its entities that protect a key.
    entities: Vec<&'r Entity>,
    prefab: String,
    placed: bool,
    updated: bool,
    /// Its values beside those it held before the run, or for one placed or
    /// updated the prefab's own.
    run: Held,
}

/// Judge every instance the run placed, updated or gave a protected value.
/// Where it did none, nothing is looked up.
pub(in crate::map::verbs::edit) fn judge(run: &Run<'_>) -> Verdict {
    let mut verdict = Verdict::default();
    let mut given = run.given();
    if given.is_empty() {
        return verdict;
    }
    let sources = run.sources(&given);
    let read = sources
        .iter()
        .filter_map(|(name, source)| Some((name.as_str(), source.as_ref().ok()?)));
    let prefabs: BTreeMap<&str, Prefab<'_>> = read
        .chain(run.saved)
        .map(|(name, source)| (name, Prefab::of(source)))
        .collect();
    let whole = |given: &&mut Given<'_>| given.placed || given.updated;
    for given in given.iter_mut().filter(whole) {
        if let Some(prefab) = prefabs.get(given.prefab.as_str()) {
            given.run = Held::beside(given.marker, &given.entities, &prefab.labelled);
        }
    }
    given.retain(|given| !given.run.values.is_empty());

    let path = Path::new(run.first.input.typed.as_str());
    let definitions = &*run.first.definitions;
    let view = &run.after.view;
    let present: Vec<Option<&Prefab<'_>>> = given
        .iter()
        .map(|given| {
            let prefab = prefabs.get(given.prefab.as_str())?;
            let made = prefab.source.made(view, given.group, path, definitions);
            made.then_some(prefab)
        })
        .collect();
    let gave: Vec<Held> = given.iter().map(|given| given.run.clone()).collect();
    let first = run.first.document().entities_by_id();
    let edited = |id: &Id| run.edited(&first, &given, &prefabs, id);
    let compared = |held| Comparison::of(view.document, run.now, held, definitions, &edited);
    let Some(before) = compared(&gave) else {
        return verdict;
    };
    // An instance of another version is held against what it was.
    let own: Vec<Held> = given
        .iter()
        .zip(&present)
        .map(|(given, present)| {
            present.map_or_else(|| given.run.clone(), |prefab| given.beside(prefab))
        })
        .collect();
    let beside = (own != gave).then(|| compared(&own));
    // `None` where every instance now holds the prefab's own values.
    let beside = match &beside {
        None => Some(&before),
        Some(beside) => beside.as_ref(),
    };

    for (at, given) in given.iter().enumerate() {
        let prefab = prefabs.get(given.prefab.as_str());
        let words = Words::new(run, given, prefab);
        let present = present[at].is_some();
        let cuts = beside.map_or_else(Vec::new, |beside| given.cuts(at, beside, present));
        let of_cuts = || cuts.iter().map(|cut| cut.changed.id.clone());
        verdict.judged.extend(of_cuts());
        if !cuts.is_empty() {
            let outdated = prefab.filter(|_| !present);
            let mends = |prefab: &Prefab<'_>| {
                let rebuilt = Rebuilt::of(view, given.group, &prefab.index.view);
                let compared = rebuilt.compared(definitions);
                compared.is_none_or(|compared| compared.changed.iter().all(|held| held.given))
            };
            if outdated.is_some_and(mends) {
                verdict.warnings.push(words.until_rebuilt(&cuts));
                verdict.told.extend(of_cuts());
            } else {
                verdict.problems.extend(words.refusals(&cuts));
            }
        }
        for changed in before.changed.iter().filter(|held| held.instance == at) {
            let id = &changed.id;
            if changed.given {
                // An update tells of what it changes, not of what stood so.
                let news = !given.updated || run.reached(id, &changed.lost);
                if !changed.lost.is_empty() && news {
                    verdict.warnings.push(words.to_give(changed));
                    verdict.told.insert(id.clone());
                    verdict.judged.insert(id.clone());
                }
                continue;
            }
            // One left with nothing by no fault of a value the run gave, as
            // where it took a name back, stays the rename guard's.
            let mut others = beside.iter().flat_map(|beside| &beside.changed);
            if !others.any(|other| other.id == *id) && before.reaches_beside(run.now, id) {
                verdict.judged.insert(id.clone());
            }
        }
    }
    verdict
}

/// A prefab the run's instances come from.
struct Prefab<'s> {
    source: &'s Source,
    index: Index<'s>,
    labelled: Labelled<'s>,
}

impl<'s> Prefab<'s> {
    fn of(source: &'s Source) -> Self {
        let index = Index::build(&source.document);
        Self {
            source,
            labelled: Labelled::of(&index.view),
            index,
        }
    }
}

impl Given<'_> {
    /// Its values beside the prefab's own, and beside what they were on an
    /// entity the prefab has none like.
    fn beside(&self, prefab: &Prefab<'_>) -> Held {
        let mut held = Held::beside(self.marker, &self.entities, &prefab.labelled);
        let of = |value: &&Value| {
            let mut entities = self.entities.iter();
            entities.any(|held| held.id == value.entity && prefab.labelled.get(held).is_none())
        };
        held.values
            .extend(self.run.values.iter().filter(of).cloned());
        held
    }

    /// The references of this instance, the one `at` in `beside`, that a
    /// value the run gave takes from what they reach. In one not of the
    /// prefab as it is now a reference may gain a target: nothing tells what
    /// it reached in the prefab it came from.
    fn cuts<'c>(&self, at: usize, beside: &'c Comparison<'_>, present: bool) -> Vec<Cut<'c>> {
        let gave = |value: &&Value| {
            let mut given = self.run.values.iter();
            given.any(|given| (given.entity, &given.key) == (value.entity, &value.key))
        };
        let mut cuts = beside.cuts(at);
        cuts.retain(|cut| (present || !cut.changed.lost.is_empty()) && cut.causes.iter().any(gave));
        cuts
    }
}

impl<'r> Run<'r> {
    /// Whether the reference `id` reached any of `targets` before the run.
    fn reached(&self, id: &Id, targets: &[NodeId]) -> bool {
        let read = self.read.get(id);
        read.is_some_and(|read| read.reach.targets().iter().any(|to| targets.contains(to)))
    }

    /// Whether the run gave the key of `id` what it states. In an instance it
    /// placed or updated, that is what the prefab's own entity does not.
    fn edited(
        &self,
        first: &ById<'_>,
        given: &[Given<'_>],
        prefabs: &BTreeMap<&str, Prefab<'_>>,
        id: &Id,
    ) -> bool {
        let view = &self.after.view;
        let object = view.object_at(id.from);
        let mut made = given.iter().filter(|given| given.placed || given.updated);
        let made =
            made.find(|made| object.is_some_and(|held| self.after.contains(made.group, held)));
        let was = match made {
            Some(made) => {
                let prefab = prefabs.get(made.prefab.as_str());
                let at = Words::new(self, made, prefab).counterpart(id.from);
                prefab
                    .zip(at)
                    .map(|(prefab, at)| prefab.index.view.entity(at))
            }
            None => self.earlier(first, id.from),
        };
        let was = was.and_then(|was| was.property(&id.key));
        !was.is_some_and(|was| holds_token(was, &id.token))
    }

    /// Each instance the run placed or updated, and each it gave a protected
    /// value.
    fn given(&self) -> Vec<Given<'r>> {
        let view: &'r View<'r> = &self.after.view;
        let first = self.first.document().entities_by_id();
        let mut given = Vec::new();
        for (group, entities) in protecting(view) {
            let marker = view.document.entities[view.groups[group].source].id;
            let placed = self.earlier(&first, marker).is_none();
            let updated = self.updated.contains(&marker);
            let mut values = Vec::new();
            for entity in entities.iter().filter(|_| !placed && !updated) {
                if let Some(old) = self.earlier(&first, entity.id)
                    && !old.shares_body(entity)
                {
                    values.extend(differing(entity, |key| old.property(key)));
                }
            }
            let name = InstanceName::read(&view.groups[group].name);
            if let Some(name) = name
                && (placed || updated || !values.is_empty())
            {
                given.push(Given {
                    group,
                    marker,
                    entities,
                    prefab: name.prefab,
                    placed,
                    updated,
                    run: Held { marker, values },
                });
            }
        }
        given
    }

    /// Node `id` in the first map, or what it is a copy of there.
    fn earlier<'d>(&self, first: &ById<'d>, id: NodeId) -> Option<&'d Entity> {
        let mut nodes = std::iter::once(id).chain(self.copied.sources(id));
        nodes.find_map(|id| first.get(id))
    }

    /// The prefab of each instance `given`, by name, as on disk, but the one
    /// the run writes.
    fn sources(&self, given: &[Given<'_>]) -> BTreeMap<String, Result<Source, Unusable>> {
        let path = Path::new(self.first.input.typed.as_str());
        let library = Library::of_map(path);
        let mut sources = BTreeMap::new();
        let written = self.saved.map(|(name, _)| name);
        for Given { prefab, .. } in given {
            if written == Some(prefab.as_str()) {
                continue;
            }
            sources.entry(prefab.clone()).or_insert_with(|| {
                let map = self.after.view.document;
                Source::read(&library, prefab, map, path, &self.first.definitions)
            });
        }
        sources
    }
}
