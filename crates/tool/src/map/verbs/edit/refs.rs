//! The rename and drop guard. An edit that takes a `name` or a tag off an
//! entity, or gives another entity the same name, must not leave a map
//! reference that reached one target without it: it refuses and lists them,
//! or with `--with-refs` rewrites the ones that reached a renamed entity.
//! Each edit records the names and tags it took and gave. The last map is
//! judged once, by what each reference reached in the map as read: a door and
//! its trigger removed together pass, and lines that lead to one map get one
//! verdict in any order.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

mod carried;
mod fault;
mod judged;
mod names;
mod rewrite;
mod settled;

use std::collections::{HashMap, HashSet};

pub(super) use judged::{Judged, judge};
pub(super) use rewrite::Rewrites;
pub(super) use settled::{Edit, Settled};

use super::Session;
use crate::map::document::{Document, Entity, NodeId};
use crate::map::edit::report::objects;
use crate::map::query::refs::{SPAWNED_TAGS_KEY, name, tags};
use crate::map::references::{Id, Reads};
use settled::states;

/// How an entity gives what it is found by.
#[derive(Clone, Copy, PartialEq, Eq)]
enum By {
    Name,
    Tag,
    /// A tag the entity gives and does not carry.
    Spawned,
}

/// A name or tag one entity lost: renamed to `new`, or dropped.
struct Change {
    entity: NodeId,
    old: String,
    new: Option<String>,
    by: By,
}

impl Change {
    /// Whether a key that reads `reads` found the entity by it.
    fn told(&self, reads: Reads) -> bool {
        reads.by_text() || (self.by == By::Name) == reads.names_one()
    }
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
                    by: By::Name,
                }));
                changes
                    .named
                    .extend(now.map(|now| (old.id, now.to_string())));
            }
            changes.tags(old.id, tags(old), new.map(tags), By::Tag);
            changes.tags(old.id, spawned(old), new.map(spawned), By::Spawned);
        }
        changes
    }

    fn tags(&mut self, entity: NodeId, was: Vec<&str>, now: Option<Vec<&str>>, by: By) {
        let now = now.unwrap_or_default();
        let gone: Vec<&str> = was.iter().copied().filter(|t| !now.contains(t)).collect();
        let came: Vec<&str> = now.iter().copied().filter(|t| !was.contains(t)).collect();
        let renamed = (gone.len() == 1 && came.len() == 1).then(|| came[0].to_string());
        self.lost.extend(gone.into_iter().map(|token| Change {
            entity,
            old: token.to_string(),
            new: renamed.clone(),
            by,
        }));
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
    /// Whether it was only given to what spawns, which carries nothing yet.
    spawned: bool,
    /// The entities it did it to, each as the edit read it.
    owners: Vec<(NodeId, String)>,
    with_refs: bool,
    /// Whether the verb takes `--with-refs`.
    takes_refs: bool,
    rebuilds: bool,
}

impl Loss {
    fn renamed_to(&self) -> Option<&str> {
        match &self.did {
            Did::Lost { renamed_to } => renamed_to.as_deref(),
            Did::Took => None,
        }
    }
}

/// What one edit did to the names and tags of its map.
#[derive(Default)]
pub(super) struct Lost {
    pub(super) losses: Vec<Loss>,
    pub(super) rewrites: Rewrites,
}

/// What the edit took away and gave, each token once, in the order the file
/// lost it. `--with-refs` rewrites here the references to what it renamed.
pub(super) fn losses(session: &mut Session<'_>) -> Lost {
    let changes = Changes::between(session.run.before, &session.run.doc);
    if changes.lost.is_empty() && changes.named.is_empty() {
        return Lost::default();
    }
    let mut rewrites = Rewrites::default();
    if session.common.with_refs {
        let order = followed(session, &changes, &mut rewrites);
        if !rewrites.is_empty() {
            rewrite::rewrite(session, order.iter(), &rewrites);
        }
    }
    Lost {
        losses: record(session, &changes),
        rewrites,
    }
}

/// Give `rewrites` the new name of each reference that goes with what the
/// edit renamed, by what it reached in the run's first map: the one target
/// its name found, or all that its tag did. They come in file order.
fn followed(session: &Session<'_>, changes: &Changes, rewrites: &mut Rewrites) -> Vec<Id> {
    let opening = session.opening;
    let by_id = session.run.doc.entities_by_id();
    let mut lost: HashMap<NodeId, Vec<&Change>> = HashMap::new();
    for change in &changes.lost {
        lost.entry(change.entity).or_default().push(change);
    }
    let mut order = Vec::new();
    for read in opening.references().iter() {
        let (id, reads) = (&read.id, read.reads);
        let settled = opening.settled.as_ref();
        let first = settled.and_then(|settled| settled.follows(id));
        let targets = first.unwrap_or(&read.reach).targets();
        // What rides by its group alone names nothing.
        if id.token.is_empty() {
            continue;
        }
        let took = targets.iter().flat_map(|target| lost.get(target)).flatten();
        let took = took.filter(|change| change.old == id.token && change.told(reads));
        let new: HashSet<Option<&str>> = took.map(|change| change.new.as_deref()).collect();
        let Some(new) = new
            .iter()
            .next()
            .copied()
            .flatten()
            .filter(|_| new.len() == 1)
        else {
            continue;
        };
        // Of several it follows none before the last has gone the same way.
        let mut standing = targets.iter().filter_map(|&target| by_id.get(target));
        let went = |target: &Entity| {
            let now = lost.get(&target.id).into_iter().flatten();
            let mut now = now.filter(|change| change.old == id.token && change.told(reads));
            now.next().is_some()
                || settled.is_some_and(|settled| settled.renamed(target.id, &id.token, new))
        };
        let gone = |target: &Entity| !reads.answered(target, &id.token);
        if states(by_id.get(id.from), id)
            && standing.all(|target| gone(target) && reads.answered(target, new) && went(target))
        {
            rewrites.insert(id, new.to_string());
            order.push(id.clone());
        }
    }
    order
}

/// `changes` by token, each with the entities it was done to.
fn record(session: &Session<'_>, changes: &Changes) -> Vec<Loss> {
    let objects = objects(&session.index.view);
    let owner = |entity: NodeId| {
        let object = objects.get(&entity);
        let named = object.map(|&object| session.describe(object));
        (entity, named.unwrap_or_else(|| "an entity".to_string()))
    };
    let mut losses: Vec<Loss> = Vec::new();
    let mut known: HashMap<(&str, bool, bool), usize> = HashMap::new();
    let mut add = |token, did: Did, spawned, entity| {
        let place = *known
            .entry((token, spawned, did == Did::Took))
            .or_insert_with(|| {
                losses.push(Loss {
                    line: None,
                    token: token.to_string(),
                    did: did.clone(),
                    spawned,
                    owners: Vec::new(),
                    with_refs: session.common.with_refs,
                    takes_refs: session.common.takes_refs,
                    rebuilds: session.common.rebuilds,
                });
                losses.len() - 1
            });
        let loss = &mut losses[place];
        loss.owners.push(owner(entity));
        if loss.did != did {
            loss.did = Did::Lost { renamed_to: None };
        }
    };
    for change in &changes.lost {
        let renamed_to = change.new.clone();
        let spawned = change.by == By::Spawned;
        add(
            change.old.as_str(),
            Did::Lost { renamed_to },
            spawned,
            change.entity,
        );
    }
    for (entity, name) in &changes.named {
        add(name.as_str(), Did::Took, false, *entity);
    }
    losses
}
