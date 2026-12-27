//! The report on references a run turned to another target, or left with
//! none: a name finds the closest match outward from its own group, so
//! adding, grouping or copying an object can turn a reference nobody edited.
//! `rides` says it of lights, and `refs` refuses what a rename or a removal
//! breaks.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{HashMap, HashSet};

use super::chain::Lineage;
use super::rides::linked_copy;
use super::session::Notes;
use crate::map::document::{Document, Entity, NodeId};
use crate::map::edit::report::objects;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::query::refs::{SPAWNED_TAGS_KEY, carries};
use crate::map::references::{Id, Reach, Reads, Reference, References};
use crate::map::view::ObjectId;

/// How many objects a line names before it counts the rest.
const NAMED: usize = 4;

/// Whether an edit from `before` to `after` can change what a reference
/// reaches. What it moves or reshapes cannot, and most edits do no more.
pub(super) fn relevant(before: &Document, after: &Document) -> bool {
    if before.entities.len() != after.entities.len() {
        return true;
    }
    let by_id = before.entities_by_id();
    after.entities.iter().any(|now| {
        by_id.get(now.id).is_none_or(|old| {
            !now.shares_body(old)
                && (now.brushes.is_empty() != old.brushes.is_empty() || !same_keys(old, now))
        })
    })
}

/// The keys a motion writes, which no lookup reads but to find them there.
const MOTION_KEYS: [&str; 5] = ["origin", "angle", "angles", "mangle", "_tb_transformation"];

/// Whether two states of an entity have the same keys, but for where it
/// stands.
fn same_keys(old: &Entity, now: &Entity) -> bool {
    old.properties.len() == now.properties.len()
        && old.properties.iter().all(|(key, value)| {
            let held = now.property(key);
            held == Some(value) || held.is_some() && MOTION_KEYS.contains(&key.as_str())
        })
}

/// What each reference of a run's maps first reached: in the map as read, or
/// once a line gave it a target.
pub(super) struct Settled(HashMap<Id, Reach>);

impl Settled {
    pub(super) fn of(first: &References) -> Self {
        let first = first.iter();
        Self(
            first
                .map(|held| (held.id.clone(), held.reach.clone()))
                .collect(),
        )
    }

    /// Take the references of the map one more line left.
    pub(super) fn take(&mut self, now: &References) {
        for held in now.iter() {
            let found = !held.reach.targets().is_empty();
            match self.0.get_mut(&held.id) {
                // What dangled and now finds something was given it.
                Some(reach) if found && is_nothing(reach) => *reach = held.reach.clone(),
                Some(_) => {}
                None => {
                    self.0.insert(held.id.clone(), held.reach.clone());
                }
            }
        }
    }

    /// What `id` first reached, or for a copy what its source did.
    fn first(&self, id: &Id, copied: &Lineage) -> Option<&Reach> {
        let sources = copied.sources(id.from).filter_map(|from| {
            let movers = id.mover.into_iter().flat_map(|mover| {
                std::iter::once(mover)
                    .chain(copied.sources(mover))
                    .map(Some)
            });
            let movers = movers.chain(id.mover.is_none().then_some(None));
            let mut held = movers.filter_map(|mover| {
                self.0.get(&Id {
                    from,
                    mover,
                    ..id.clone()
                })
            });
            held.next()
        });
        sources.last().or_else(|| self.0.get(id))
    }
}

fn is_nothing(reach: &Reach) -> bool {
    match reach {
        Reach::Missing => true,
        Reach::All(targets) => targets.is_empty(),
        Reach::One(_) | Reach::Several(_) | Reach::OtherCopy(_) => false,
    }
}

/// Say of each reference of `now`, the last map's, that reaches another
/// target than it first did what both are, and how to turn it back. A copy
/// should reach the copy of what its source reached, or the same target.
/// What the build would refuse is a warning. `told` names those the run
/// warned of already.
pub(super) fn report(
    after: &Index<'_>,
    before: &Index<'_>,
    settled: &Settled,
    now: &References,
    copied: &Lineage,
    told: &HashSet<Id>,
    notes: &mut Notes,
) {
    let mut words = None;
    // Names several share, told once for a reference and its copies.
    let mut shared: HashSet<(&str, &[NodeId])> = HashSet::new();
    for held in now.iter() {
        // `rides` tells of lights.
        if held.reads == Reads::Mover || told.contains(&held.id) {
            continue;
        }
        let Some(first) = settled.first(&held.id, copied) else {
            continue;
        };
        if held.reach == *first {
            continue;
        }
        if let Reach::Several(nodes) = &held.reach {
            let new = shared.insert((held.id.token.as_str(), nodes));
            if !new && copied.sources(held.id.from).next().is_some() {
                continue;
            }
        }
        let words = words.get_or_insert_with(|| Told {
            before,
            after,
            copied,
            read: objects(&before.view),
            now: objects(&after.view),
        });
        let Some((said, refused)) = words.change(held, first) else {
            continue;
        };
        if refused {
            notes.warn_once(format!("warning: {said}"));
        } else {
            notes.notes.push(said);
        }
    }
}

/// What a line of the report reads.
struct Told<'r> {
    before: &'r Index<'r>,
    after: &'r Index<'r>,
    copied: &'r Lineage,
    read: HashMap<NodeId, ObjectId>,
    now: HashMap<NodeId, ObjectId>,
}

impl Told<'_> {
    /// What to say of `held`, which first came to `first`, and whether the
    /// build refuses what it comes to.
    fn change(&self, held: &Reference, first: &Reach) -> Option<(String, bool)> {
        if !held.reads.names_one() {
            return self.tagged(held, first.targets());
        }
        let Reach::One(was) = *first else {
            let Reach::One(now) = held.reach else {
                return None;
            };
            let Reach::Several(several) = first else {
                return None;
            };
            let said = format!(
                "{} now reaches {}; it found {} equally close before, and the build refused that",
                self.reference(held),
                self.named(now),
                several.len()
            );
            return Some((said, false));
        };
        let reference = self.reference(held);
        let from = self.named(held.id.from);
        let key = &held.id.key;
        let token = &held.id.token;
        let before = self.named(was);
        Some(match &held.reach {
            Reach::One(now) if self.is_or_copies(*now, was) => return None,
            Reach::One(now) => {
                let said = format!(
                    "{reference} now reaches {}, the closest of that name; it reached {before} \
                     before. To turn it back, give that one a name of its own and name it here: \
                     `set {before} name=<another> --with-refs`, then `set {from} {key}=<another>`",
                    self.named(*now)
                );
                (said, false)
            }
            Reach::Several(now) => {
                let nodes: Vec<NodeId> = now.clone();
                let said = format!(
                    "{reference} now finds {} equally close, {}, and the build refuses that; it \
                     reached {before} before. {}",
                    nodes.len(),
                    self.list(&nodes),
                    self.part(&nodes, was, token)
                );
                (said, true)
            }
            Reach::OtherCopy(now) => {
                let said = format!(
                    "{reference} now finds {}, in another copy of its group, and the build \
                     refuses that for a landmark; it reached {before} before. `put` a \
                     teleport_destination named `{token}` in its own group",
                    self.named(*now)
                );
                (said, true)
            }
            Reach::Missing | Reach::All(_) => {
                let said = format!(
                    "{reference} now reaches nothing; it reached {before} before. Name in `{key}` \
                     what the map holds"
                );
                (said, true)
            }
        })
    }

    /// As [`Told::change`], for a key that reaches all that carry a tag.
    fn tagged(&self, held: &Reference, was: &[NodeId]) -> Option<(String, bool)> {
        if was.is_empty() {
            return None;
        }
        let now = held.reach.targets();
        let came: Vec<NodeId> = now
            .iter()
            .copied()
            .filter(|&now| {
                !was.iter()
                    .any(|&was| now == was || self.copies(held, now, was))
            })
            .collect();
        // One that lost its tag is `refs`' to tell.
        let gone: Vec<NodeId> = was
            .iter()
            .copied()
            .filter(|&was| self.still_carries(was, &held.id.token))
            .filter(|&was| {
                !now.iter()
                    .any(|&now| now == was || self.copies(held, now, was))
            })
            .collect();
        if came.is_empty() && gone.is_empty() {
            return None;
        }
        let reference = self.reference(held);
        let from = self.named(held.id.from);
        let key = &held.id.key;
        let own_tag = |nodes: &[NodeId]| {
            format!(
                "give {} a tag of {} own, and name it in `{key}`",
                self.list(nodes),
                if nodes.len() == 1 { "its" } else { "their" }
            )
        };
        let grouped = held.reads == Reads::Driven && self.scoped(held.id.from);
        Some(if now.is_empty() {
            let gone = self.list(&gone);
            let said = format!(
                "{reference} now reaches nothing: its `target_scope` keeps it to its own group, \
                 and the build refuses that; it reached {gone} before. `put` them in one group \
                 again, or `unset {from} target_scope` and give {gone} a tag of its own, named in \
                 `{key}`"
            );
            (said, true)
        } else if gone.is_empty() {
            let said = format!(
                "{reference} now reaches {} too, beside {}. To keep it from that, {}",
                self.list(&came),
                self.list(was),
                own_tag(was)
            );
            (said, false)
        } else {
            let mend = if grouped {
                "`put` them in one group again, or ".to_string()
            } else {
                String::new()
            };
            let said = format!(
                "{reference} now reaches {}; it reached {} before. To turn it back, {mend}{}",
                self.list(now),
                self.list(was),
                own_tag(&gone)
            );
            (said, false)
        })
    }

    /// Whether `held` is a copy, for which reaching `now`, a copy of `was`,
    /// is as its source did.
    fn copies(&self, held: &Reference, now: NodeId, was: NodeId) -> bool {
        self.copied.sources(held.id.from).next().is_some()
            && self.copied.sources(now).any(|source| source == was)
    }

    fn is_or_copies(&self, now: NodeId, was: NodeId) -> bool {
        now == was || self.copied.sources(now).any(|source| source == was)
    }

    fn entity(&self, id: NodeId) -> Option<&Entity> {
        let last = self.after.view.document;
        last.entity_position(id).map(|at| &last.entities[at])
    }

    fn still_carries(&self, id: NodeId, token: &str) -> bool {
        self.entity(id).is_some_and(|entity| {
            let spawned = entity.property(SPAWNED_TAGS_KEY).unwrap_or_default();
            carries(entity, token) || spawned.split_whitespace().any(|tag| tag == token)
        })
    }

    fn scoped(&self, id: NodeId) -> bool {
        self.entity(id)
            .is_some_and(|entity| entity.property("target_scope").is_some())
    }

    /// How to leave one of `nodes`, which share a name, for a reference that
    /// reached `was`.
    fn part(&self, nodes: &[NodeId], was: NodeId, token: &str) -> String {
        let other = nodes.iter().copied().find(|&node| node != was);
        let set = other.map_or_else(String::new, |other| {
            format!(
                ", as `set {} name=<another> --with-refs` does",
                self.named(other)
            )
        });
        let view = &self.after.view;
        let entities: Vec<usize> = nodes
            .iter()
            .filter_map(|node| match self.now.get(node) {
                Some(&ObjectId::Entity(entity)) => Some(entity),
                _ => None,
            })
            .collect();
        match linked_copy(view, &entities) {
            Some(copy) => format!(
                "A `set` in one linked copy reaches every copy, so `unlink {}` first, then give \
                 the one there a name of its own{set}",
                shell_word(self.after.descriptor(ObjectId::Group(copy)))
            ),
            None => format!("Give all but one `{token}` a name of its own{set}"),
        }
    }

    fn reference(&self, held: &Reference) -> String {
        let node = held.id.mover.map_or_else(String::new, |mover| {
            format!(", a node of {},", self.named(mover))
        });
        format!(
            "{}: {} = {}{node}",
            self.named(held.id.from),
            held.id.key,
            held.id.token
        )
    }

    /// `id` as it is addressed now, or as it was when it is gone.
    fn named(&self, id: NodeId) -> String {
        let now = self.now.get(&id);
        let now = now.map(|&object| self.after.shell_descriptor(object));
        now.or_else(|| {
            let read = self.read.get(&id);
            read.map(|&object| self.before.shell_descriptor(object))
        })
        .map_or_else(|| "an entity".to_string(), |named| named.into_owned())
    }

    fn list(&self, nodes: &[NodeId]) -> String {
        listed(nodes, |node| self.named(node))
    }
}

/// The first few of `nodes`, each as `named` says it.
pub(super) fn listed(nodes: &[NodeId], named: impl Fn(NodeId) -> String) -> String {
    let first: Vec<String> = nodes.iter().take(NAMED).map(|&node| named(node)).collect();
    let rest = match nodes.len().saturating_sub(NAMED) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    format!("{}{rest}", first.join(", "))
}
