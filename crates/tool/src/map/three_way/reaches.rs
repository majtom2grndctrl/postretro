//! What the merge changed of what names reach: a `target` that now finds
//! another, and a light that rides another mover. `check` cannot see a name
//! that reaches one other thing.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::{BTreeSet, HashMap};

use super::after::After;
use super::subject::Who;
use crate::map::carried_lights::carried_lights;
use crate::map::document::NodeId;
use crate::map::fgd::Definitions;
use crate::map::references::{CARRIER_KEY, Id, Reach, References};
use crate::map::view::ObjectId;

/// A key whose value reaches something else than it did on its own side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Redirected {
    pub(super) from: usize,
    pub(super) key: String,
    pub(super) token: String,
    /// The side whose reference it was.
    pub(super) own: Who,
    pub(super) was: Vec<usize>,
    /// What it reaches now: nothing, where several are as close.
    pub(super) now: Vec<usize>,
    /// Those several.
    pub(super) as_close: Vec<usize>,
}

/// A light that rides another mover than on its own side, or now rides one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ridden {
    pub(super) light: usize,
    pub(super) own: Who,
    pub(super) was: Option<usize>,
    pub(super) now: Option<usize>,
}

pub(super) fn references(after: &After<'_, '_>, definitions: &Definitions) -> Vec<Redirected> {
    let file = |who: Who| after.subjects.side(who).file.view.document;
    let sides = Who::BOTH.map(|who| References::of(file(who), definitions));
    let result = References::of(after.index.view.document, definitions);
    // By what holds it, its key, its token and the mover it stands for.
    type Key<'r> = (usize, &'r str, &'r str, Option<usize>);
    fn key<'r>(after: &After<'_, '_>, who: Option<Who>, id: &'r Id) -> Option<Key<'r>> {
        let of = |node: NodeId| after.subject(who, node);
        let mover = match id.mover {
            Some(mover) => Some(of(mover)?),
            None => None,
        };
        Some((of(id.from)?, &id.key, &id.token, mover))
    }
    let reached = |who: Option<Who>, reach: &Reach| -> BTreeSet<usize> {
        let targets = reach.targets().iter();
        targets
            .filter_map(|&node| after.subject(who, node))
            .collect()
    };
    let by_key = [0, 1].map(|at| {
        let who = Who::BOTH[at];
        let held = sides[at].iter().filter(|held| !held.id.token.is_empty());
        held.filter_map(|held| Some((key(after, Some(who), &held.id)?, &held.reach)))
            .collect::<HashMap<Key<'_>, &Reach>>()
    });
    let now: HashMap<Key<'_>, &Reach> = result
        .iter()
        .filter_map(|held| Some((key(after, None, &held.id)?, &held.reach)))
        .collect();
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    for (at, held) in by_key.iter().enumerate() {
        let mut held: Vec<&Key<'_>> = held.keys().collect();
        held.sort_unstable();
        for &key in held {
            let (from, name, token, _) = key;
            // The result may hold another value there, or not hold it at all.
            let object = after.object(from);
            let holds = object.is_some_and(|object| match object {
                ObjectId::Entity(entity) => {
                    let value = after.index.view.entity(entity).property(name);
                    value.is_some() && value == in_file(after, Who::BOTH[at], from, name)
                }
                _ => false,
            });
            if !holds || !seen.insert(key) {
                continue;
            }
            let reaches = now.get(&key).map(|reach| reached(None, reach));
            if reaches.is_none() && key.3.is_some() {
                // It stands for that mover no more, and for another as ever.
                continue;
            }
            let reaches = reaches.unwrap_or_default();
            let was = [0, 1].map(|side| {
                let reach = by_key[side].get(&key)?;
                Some(reached(Some(Who::BOTH[side]), reach))
            });
            if was.iter().flatten().any(|was| *was == reaches) {
                continue;
            }
            let own = Who::BOTH.into_iter().zip(&was);
            let own = own.filter_map(|(who, was)| Some((who, was.as_ref()?)));
            if let Some((own, was)) = own.into_iter().find(|(_, was)| !was.is_empty()) {
                found.push(Redirected {
                    from,
                    key: name.to_string(),
                    token: token.to_string(),
                    own,
                    was: was.iter().copied().collect(),
                    now: reaches.into_iter().collect(),
                    as_close: match now.get(&key) {
                        Some(Reach::Several(found)) => {
                            let found = found.iter();
                            found.filter_map(|&at| after.subject(None, at)).collect()
                        }
                        _ => Vec::new(),
                    },
                });
            }
        }
    }
    found
}

fn in_file<'a>(after: &'a After<'_, '_>, who: Who, subject: usize, key: &str) -> Option<&'a str> {
    after.subjects.in_file(who, subject)?.property(key)
}

/// The lights that ride another mover, but for those whose own `carrier` is
/// among `redirected`.
pub(super) fn rides(after: &After<'_, '_>, redirected: &[Redirected]) -> Vec<Ridden> {
    let is_told = |light: usize| {
        let mut told = redirected.iter();
        told.any(|held| held.from == light && held.key == CARRIER_KEY)
    };
    let movers = |who: Option<Who>| -> HashMap<usize, Option<usize>> {
        let index = match who {
            Some(who) => after.subjects.side(who).file,
            None => after.index,
        };
        let view = &index.view;
        let of = |entity: usize| {
            let node = view.node_of(ObjectId::Entity(entity))?;
            after.subject(who, node)
        };
        let lights = carried_lights(view).into_iter();
        lights
            .filter_map(|(light, ride)| {
                let mover = ride.ok().and_then(|ride| of(ride.mover));
                Some((of(light)?, mover))
            })
            .collect()
    };
    let [ours, theirs] = Who::BOTH.map(|who| movers(Some(who)));
    let mut now: Vec<(usize, Option<usize>)> = movers(None).into_iter().collect();
    now.sort_unstable();
    let mut found = Vec::new();
    for (light, mover) in now {
        let was = [
            (Who::Ours, ours.get(&light)),
            (Who::Theirs, theirs.get(&light)),
        ];
        let was: Vec<(Who, Option<usize>)> = was
            .into_iter()
            .filter_map(|(who, was)| Some((who, *was?)))
            .collect();
        if let Some(&(own, before)) = was.first()
            && was.iter().all(|&(_, was)| was != mover)
            && !is_told(light)
        {
            found.push(Ridden {
                light,
                own,
                was: before,
                now: mover,
            });
        }
    }
    found
}
