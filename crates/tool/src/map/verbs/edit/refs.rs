//! The rename and drop guard. An edit that takes a `name` or a tag off an
//! entity, or gives another entity the same name, must not leave a map
//! reference that reached one target without it: it refuses and lists them,
//! or with `--with-refs` rewrites the ones that reached a renamed entity.
//! Each edit records the references it broke, by the compiler's lookup before
//! and after it, and the last map judges them once: a door and its trigger
//! removed together pass, and so does a reference a later line of a recipe
//! repairs.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

mod judged;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub(super) use judged::{Judged, judge};

use super::Session;
use crate::map::document::{Document, Entity, NodeId};
use crate::map::edit::report::objects;
use crate::map::query::refs::{holds_token, name, tags};
use crate::map::references::{Id, Reach, Reads, References};

/// The key by which a spawner gives tags to what it spawns.
pub(super) const SPAWNED_TAGS_KEY: &str = "spawned_tags";

/// A name or tag one entity lost: renamed to `new`, or dropped.
struct Change {
    entity: NodeId,
    old: String,
    new: Option<String>,
    /// A tag the entity gives and does not carry.
    spawned: bool,
}

/// What an edit did to names and tags.
#[derive(Default)]
struct Changes {
    lost: Vec<Change>,
    /// Each entity as read that took a name, and the name.
    named: Vec<(NodeId, String)>,
}

impl Changes {
    /// Every name and tag each entity of `before` no longer carries in
    /// `after`, and every name it took. A tag list that loses one token and
    /// gains one renames it; any other loss drops it.
    fn between(before: &Document, after: &Document) -> Self {
        let mut changes = Self::default();
        let after_by_id = after.entities_by_id();
        for old in &before.entities {
            let new = after_by_id.get(old.id);
            if new.is_some_and(|new| new.shares_body(old)) {
                continue;
            }
            let was = name(old).map(str::trim);
            let now = new.and_then(name).map(str::trim);
            if was != now {
                changes.lost.extend(was.map(|was| Change {
                    entity: old.id,
                    old: was.to_string(),
                    new: now.map(str::to_string),
                    spawned: false,
                }));
                changes
                    .named
                    .extend(now.map(|now| (old.id, now.to_string())));
            }
            changes.tags(old.id, tags(old), new.map(tags), false);
            changes.tags(old.id, spawned(old), new.map(spawned), true);
        }
        changes
    }

    fn tags(&mut self, entity: NodeId, was: Vec<&str>, now: Option<Vec<&str>>, spawned: bool) {
        let now = now.unwrap_or_default();
        let gone: Vec<&str> = was.iter().copied().filter(|t| !now.contains(t)).collect();
        let came: Vec<&str> = now.iter().copied().filter(|t| !was.contains(t)).collect();
        let renamed = (gone.len() == 1 && came.len() == 1).then(|| came[0].to_string());
        self.lost.extend(gone.into_iter().map(|token| Change {
            entity,
            old: token.to_string(),
            new: renamed.clone(),
            spawned,
        }));
    }

    /// What took `token` from an entity among `targets`.
    fn took<'c>(
        &'c self,
        token: &'c str,
        targets: &'c [NodeId],
    ) -> impl Iterator<Item = &'c Change> {
        let lost = self.lost.iter().filter(move |change| change.old == token);
        lost.filter(|change| targets.contains(&change.entity))
    }
}

/// The tags a spawner gives what it spawns.
fn spawned(entity: &Entity) -> Vec<&str> {
    let tags = entity.property(SPAWNED_TAGS_KEY).unwrap_or_default();
    tags.split_whitespace().collect()
}

/// What an edit did to the entities that carry a token.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Did {
    /// They lost it; `renamed_to` is the one new name each of them took.
    Lost { renamed_to: Option<String> },
    /// They took it, beside what already had it.
    Took,
}

/// A token one edit took off the entities that carried it, or gave to others.
pub(super) struct Loss {
    /// The line of a recipe that did it.
    pub(super) line: Option<usize>,
    token: String,
    did: Did,
    /// The entities it did it to, each as the edit read it.
    owners: Vec<(NodeId, String)>,
    with_refs: bool,
    /// Whether it broke a reference, though a later line mended it.
    broke: bool,
    /// The references it broke that still state what they did.
    broken: Vec<Broken>,
}

/// A reference that reached a target and lost it.
#[derive(Clone)]
struct Broken {
    id: Id,
    reads: Reads,
    /// What it reached.
    was: Vec<NodeId>,
    /// What the edit left it.
    left: Reach,
}

impl Loss {
    /// Follow the next edit, which left `document` and made each of `copied`
    /// a copy of another: a reference it rewrote or removed is no longer
    /// broken, and a copy of a broken one is.
    pub(super) fn follow(&mut self, document: &Document, copied: &HashMap<NodeId, NodeId>) {
        if self.broken.is_empty() {
            return;
        }
        let copies: Vec<Broken> = copied
            .iter()
            .flat_map(|(&copy, source)| {
                let held = self.broken.iter().filter(|held| held.id.from == *source);
                held.map(move |held| {
                    let mut held = held.clone();
                    held.id.from = copy;
                    held
                })
            })
            .collect();
        self.broken.extend(copies);
        self.broken.sort_by_key(|held| held.id.from);
        let by_id = document.entities_by_id();
        self.broken.retain(|held| {
            let from = by_id.get(held.id.from);
            let value = from.and_then(|from| from.property(&held.id.key));
            value.is_some_and(|value| holds_token(value, &held.id.token))
        });
    }
}

/// `value` with each token `old` replaced by `new`, its spacing kept.
fn rewritten(value: &str, old: &str, new: &str) -> String {
    if value.trim() == old {
        return value.replacen(old, new, 1);
    }
    let words = value.split_inclusive(char::is_whitespace);
    words
        .map(|word| {
            let token = word.trim_end();
            if token == old {
                format!("{new}{}", &word[token.len()..])
            } else {
                word.to_string()
            }
        })
        .collect()
}

/// The names `--with-refs` rewrote, by the value that stated each: its `mover`
/// is `None`, since a node named on several movers is one value.
type Rewrites = HashMap<Id, String>;

/// The value that states `id`.
fn value(id: &Id) -> Id {
    Id {
        mover: None,
        ..id.clone()
    }
}

/// Each reference the edit left without what it reached, as `after` states
/// it, by its change.
fn breaks(
    before: &References,
    after: &References,
    document: &Document,
    changes: &Changes,
    rewrites: &Rewrites,
) -> Vec<(Id, Broken, Did)> {
    let by_id = document.entities_by_id();
    let mut breaks = Vec::new();
    for read in before.iter() {
        let was = read.reach.targets();
        // What rides by its group alone names nothing.
        if was.is_empty() || read.id.token.is_empty() {
            continue;
        }
        let new = rewrites.get(&value(&read.id));
        let token = new.unwrap_or(&read.id.token);
        let id = Id {
            token: token.clone(),
            ..read.id.clone()
        };
        let stated = by_id
            .get(id.from)
            .and_then(|entity| entity.property(&id.key))
            .is_some_and(|value| holds_token(value, &id.token));
        if !stated {
            continue;
        }
        let left = match after.get(&id) {
            Some(now) if now.reads == read.reads => now.reach.clone(),
            // Nothing carries what a key found by text alone states.
            None if read.reads.by_text() => Reach::Missing,
            // The mover of a node, or the key's own meaning, is gone.
            _ => continue,
        };
        let kept = match read.reads.names_one() {
            true => left == read.reach,
            false => !left.targets().is_empty(),
        };
        if kept {
            continue;
        }
        let did = if changes.took(&read.id.token, was).next().is_some() {
            let new: HashSet<Option<&str>> = changes
                .took(&read.id.token, was)
                .map(|change| change.new.as_deref())
                .collect();
            let one = new.iter().next().copied().flatten();
            Did::Lost {
                renamed_to: one.filter(|_| new.len() == 1).map(str::to_string),
            }
        } else if finds_any(&left, |found| {
            let mut named = changes.named.iter();
            named.any(|(entity, name)| *entity == found && *name == id.token)
        }) {
            Did::Took
        } else if new.is_some() {
            // Rewritten for another mover's node, and lost to this one's.
            Did::Lost {
                renamed_to: new.cloned(),
            }
        } else {
            // A change of group and the like: `redirects` reports it.
            continue;
        };
        let broken = Broken {
            id,
            reads: read.reads,
            was: was.to_vec(),
            left,
        };
        breaks.push((read.id.clone(), broken, did));
    }
    breaks
}

/// Whether `is` holds for anything a lookup came to, taken or not.
fn finds_any(reach: &Reach, is: impl Fn(NodeId) -> bool) -> bool {
    match reach {
        Reach::Several(found) => found.iter().copied().any(is),
        Reach::OtherCopy(found) => is(*found),
        _ => reach.targets().iter().copied().any(is),
    }
}

/// What the edit took away, each token once, in the order the file lost it,
/// with the references it broke; and every reference of the map it leaves,
/// where it looked them up. `--with-refs` rewrites a rename's here.
pub(super) fn losses(session: &mut Session<'_>) -> (Vec<Loss>, Option<Rc<References>>) {
    let changes = Changes::between(session.run.before, &session.run.doc);
    if changes.lost.is_empty() && changes.named.is_empty() {
        return (Vec::new(), None);
    }
    let opening = session.opening;
    let definitions = &opening.definitions;
    let before = opening.references();
    let mut after = References::of(&session.run.doc, definitions);
    let mut rewrites = Rewrites::new();
    let mut broken = breaks(&before, &after, &session.run.doc, &changes, &rewrites);
    if session.common.with_refs {
        for (read, _, did) in &broken {
            if let Did::Lost {
                renamed_to: Some(new),
            } = did
            {
                rewrites.insert(value(read), new.clone());
            }
        }
        if !rewrites.is_empty() {
            rewrite(session, broken.iter().map(|(read, ..)| read), &rewrites);
            after = References::of(&session.run.doc, definitions);
            broken = breaks(&before, &after, &session.run.doc, &changes, &rewrites);
        }
    }
    (record(session, changes, broken), Some(Rc::new(after)))
}

/// Give each reference of `order` that `rewrites` names its new name.
fn rewrite<'r>(
    session: &mut Session<'_>,
    order: impl Iterator<Item = &'r Id>,
    rewrites: &Rewrites,
) {
    let objects = objects(&session.index.view);
    let mut done = HashSet::new();
    for id in order {
        let of = value(id);
        let Some(new) = rewrites.get(&of).filter(|_| done.insert(of)) else {
            continue;
        };
        // Each replacement builds on the value the earlier ones left, so a
        // value holding two lost tokens ends with both replaced.
        let held = session.run.entity(id.from);
        let held = held.and_then(|held| held.property(&id.key));
        let Some(value) = held.map(|held| rewritten(held, &id.token, new)) else {
            continue;
        };
        // Rewritten references are edits like any other: the lock holds.
        if let Some(&object) = objects.get(&id.from) {
            session.lock(object);
        }
        if let Err(reason) = session.run.set_key(id.from, &id.key, &value) {
            session.problems.push(reason);
        }
    }
}

/// `changes` by token, each with what it broke. A name taken, or a tag no
/// longer given to what spawns, is listed only where it broke something.
fn record(session: &Session<'_>, changes: Changes, broken: Vec<(Id, Broken, Did)>) -> Vec<Loss> {
    let objects = objects(&session.index.view);
    let owner = |entity: NodeId| {
        let object = objects.get(&entity);
        let named = object.map(|&object| session.describe(object));
        (entity, named.unwrap_or_else(|| "an entity".to_string()))
    };
    let mut losses: Vec<Loss> = Vec::new();
    for change in &changes.lost {
        let reaches = |(_, held, did): &(Id, Broken, Did)| {
            matches!(did, Did::Lost { .. }) && held.was.contains(&change.entity)
        };
        let names = |(read, ..): &(Id, Broken, Did)| read.token == change.old;
        if change.spawned && !broken.iter().any(|held| reaches(held) && names(held)) {
            continue;
        }
        let known = losses.iter_mut().find(|loss| loss.token == change.old);
        match known {
            Some(loss) => {
                loss.owners.push(owner(change.entity));
                if (Did::Lost {
                    renamed_to: change.new.clone(),
                }) != loss.did
                {
                    loss.did = Did::Lost { renamed_to: None };
                }
            }
            None => losses.push(Loss {
                line: None,
                token: change.old.clone(),
                did: Did::Lost {
                    renamed_to: change.new.clone(),
                },
                owners: vec![owner(change.entity)],
                with_refs: session.common.with_refs,
                broke: false,
                broken: Vec::new(),
            }),
        }
    }
    for (read, held, did) in broken {
        let took = did == Did::Took;
        let known = losses
            .iter_mut()
            .find(|loss| loss.token == read.token && (loss.did == Did::Took) == took);
        if let Some(loss) = known {
            loss.broke = true;
            loss.broken.push(held);
            continue;
        }
        let named = changes.named.iter();
        let owners = named.filter(|(_, name)| *name == held.id.token);
        losses.push(Loss {
            line: None,
            token: held.id.token.clone(),
            did,
            owners: owners.map(|(entity, _)| owner(*entity)).collect(),
            with_refs: session.common.with_refs,
            broke: true,
            broken: vec![held],
        });
    }
    losses
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewriting_replaces_whole_tokens_only() {
        assert_eq!(rewritten("door", "door", "gate"), "gate");
        assert_eq!(rewritten("door doorway", "door", "gate"), "gate doorway");
        assert_eq!(rewritten("a door b", "door", "gate"), "a gate b");
        assert_eq!(rewritten(" door\tb ", "door", "gate"), " gate\tb ");
        assert_eq!(rewritten("front door", "front door", "gate"), "gate");
    }
}
