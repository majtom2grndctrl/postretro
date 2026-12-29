//! The report on references a run turned to another target, or left with
//! none: a name finds the closest match outward from its own group, so
//! adding, grouping or copying an object can turn a reference nobody edited.
//! `rides` says it of lights, and `refs` refuses what a rename or a removal
//! breaks.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use super::chain::Lineage;
use super::refs::Settled;
use super::rides::linked_copy;
use super::session::Notes;
use crate::map::carried_lights::MOVER_CLASS;
use crate::map::document::{ById, Document, Entity, NodeId};
use crate::map::edit::report::objects;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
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

/// Say of each reference of `now`, the last map's, that reaches another
/// target than it first did what both are, and how to turn it back. What the
/// build would refuse is a warning. `told` names those the run warned of
/// already.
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
        let Some(first) = settled.reach(&held.id) else {
            continue;
        };
        // One the run made reached nothing as read: what the lines after it
        // gave it instead is the recipe's own doing, unless the build refuses.
        let several = matches!(held.reach, Reach::Several(_));
        let made = settled.made(&held.id);
        if made && !several && !held.reach.targets().is_empty() || !made && held.reach == *first {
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
            settled,
            last: after.view.document.entities_by_id(),
            read: objects(&before.view),
            now: objects(&after.view),
            shared: shared_out(settled, now),
            looped: looped(after.view.document, now),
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

/// What the references of `now` that find several each found alone before.
fn shared_out(settled: &Settled, now: &References) -> HashSet<NodeId> {
    let several = now
        .iter()
        .filter(|held| matches!(held.reach, Reach::Several(_)));
    several
        .filter_map(|held| match settled.reach(&held.id)? {
            Reach::One(target) => Some(*target),
            _ => None,
        })
        .collect()
}

/// The movers and waypoints of `document` on a path that comes to one of its
/// waypoints twice, which the build refuses.
fn looped(document: &Document, now: &References) -> HashSet<NodeId> {
    let steps = now.iter().filter(|held| held.reads == Reads::Waypoint);
    let steps: HashMap<NodeId, NodeId> = steps
        .filter_map(|held| match held.reach {
            Reach::One(target) => Some((held.id.from, target)),
            _ => None,
        })
        .collect();
    let entities = document.entities.iter();
    let movers = entities.filter(|entity| entity.classname() == MOVER_CLASS);
    let mut looped = HashSet::new();
    for mover in movers {
        let mut path = HashSet::from([mover.id]);
        let mut at = mover.id;
        while let Some(&next) = steps.get(&at) {
            if !path.insert(next) {
                looped.extend(path);
                break;
            }
            at = next;
        }
    }
    looped
}

/// What a line of the report reads.
struct Told<'r> {
    before: &'r Index<'r>,
    after: &'r Index<'r>,
    settled: &'r Settled,
    last: ById<'r>,
    read: HashMap<NodeId, ObjectId>,
    now: HashMap<NodeId, ObjectId>,
    /// [`shared_out`].
    shared: HashSet<NodeId>,
    /// [`looped`].
    looped: HashSet<NodeId>,
}

impl Told<'_> {
    /// What to say of `held`, which first came to `first`, and whether the
    /// build refuses what it comes to.
    fn change(&self, held: &Reference, first: &Reach) -> Option<(String, bool)> {
        if !held.reads.names_one() {
            return self.tagged(held, first.targets());
        }
        let Reach::One(was) = *first else {
            return self.unsettled(held, first);
        };
        let reference = self.reference(held);
        let key = &held.id.key;
        let token = &held.id.token;
        let before = self.named(was);
        let turn = || self.turn(held, was);
        Some(match &held.reach {
            Reach::One(now) => {
                let looped = held.reads == Reads::Waypoint && self.looped.contains(&held.id.from);
                let removed = self.entity(was).is_none();
                // Made anew in its place, it is what the author named.
                if removed && !looped && self.named(*now) == before {
                    return None;
                }
                let refused = match looped {
                    true => " Its path then goes round in a loop, and the build refuses that.",
                    false => "",
                };
                let mend = if !removed {
                    format!("To turn it back, {}", turn())
                } else {
                    format!("The run removed that one; to reach another, name it in `{key}`")
                };
                let said = format!(
                    "{reference} now reaches {}, the closest of that name; it reached {before} \
                     before.{refused} {mend}",
                    self.named(*now)
                );
                (said, looped)
            }
            Reach::Several(now) => {
                let nodes: Vec<NodeId> = now.clone();
                let said = format!(
                    "{reference} now finds {} equally close, {}, and the build refuses that; it \
                     reached {before} before. {}",
                    nodes.len(),
                    self.list(&nodes),
                    self.part(held, was)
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

    /// As [`Told::change`], for one that names one target and found none
    /// alone before.
    fn unsettled(&self, held: &Reference, first: &Reach) -> Option<(String, bool)> {
        let reference = self.reference(held);
        let key = &held.id.key;
        let (said, refused) = match (first, &held.reach) {
            (Reach::Several(several), Reach::One(now)) => (
                format!(
                    "{reference} now reaches {}; it found {} equally close before, and the build \
                     refused that",
                    self.named(*now),
                    several.len()
                ),
                false,
            ),
            (Reach::Several(several), Reach::Missing | Reach::OtherCopy(_)) => (
                format!(
                    "{reference} now reaches nothing; it found {} equally close before. Name in \
                     `{key}` what the map holds",
                    several.len()
                ),
                true,
            ),
            (_, Reach::Several(nodes))
                if first == &Reach::Missing || self.settled.made(&held.id) =>
            {
                (
                    format!(
                        "{reference} now finds {} equally close, {}, and the build refuses that. Give \
                     all but one `{}` a name of its own",
                        nodes.len(),
                        self.list(nodes),
                        held.id.token
                    ),
                    true,
                )
            }
            _ => return None,
        };
        Some((said, refused))
    }

    /// As [`Told::change`], for a key that reaches all that carry a tag.
    fn tagged(&self, held: &Reference, was: &[NodeId]) -> Option<(String, bool)> {
        let now = held.reach.targets();
        let (kept, came): (Vec<NodeId>, Vec<NodeId>) =
            now.iter().partition(|&now| was.contains(now));
        let gone = was.iter().copied().filter(|was| !now.contains(was));
        let (parted, dropped): (Vec<NodeId>, Vec<NodeId>) = gone.partition(|&gone| {
            let last = self.last.get(gone);
            last.is_some_and(|last| held.reads.answered(last, &held.id.token))
        });
        // The rename guard tells of one that lost its tag beside another, but
        // where the run rewrote the reference.
        let rewritten = self.settled.rewritten(&held.id).is_some();
        let untold = !dropped.is_empty() && (rewritten || now.is_empty());
        if was.is_empty() || came.is_empty() && parted.is_empty() && !untold {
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
        if now.is_empty() && (parted.is_empty() || !self.scoped(held.id.from)) {
            let said = format!(
                "{reference} now reaches nothing; it reached {} before. Name in `{key}` a tag \
                 that something it can reach carries",
                self.list(was)
            );
            return Some((said, true));
        }
        if now.is_empty() {
            let gone = self.list(&parted);
            let said = format!(
                "{reference} now reaches nothing: its `target_scope` keeps it to its own group, \
                 and the build refuses that; it reached {gone} before. `put` them in one group \
                 again, or `unset {from} target_scope` and give {gone} a tag of its own, named in \
                 `{key}`"
            );
            return Some((said, true));
        }
        if parted.is_empty() && !untold && !kept.is_empty() {
            let said = format!(
                "{reference} now reaches {} too, beside {}. To keep it from that, {}",
                self.list(&came),
                self.list(&kept),
                own_tag(&kept)
            );
            return Some((said, false));
        }
        let stand: Vec<NodeId> = was
            .iter()
            .copied()
            .filter(|&was| self.entity(was).is_some())
            .collect();
        let mend = if stand.is_empty() {
            format!("The run removed what it reached; to reach another, name its tag in `{key}`")
        } else if !parted.is_empty() && self.scoped(held.id.from) {
            // A scope hides what is outside the group, whatever its tag.
            format!(
                "To turn it back, `put` them in one group again, or `unset {from} target_scope` \
                 and {}",
                own_tag(&stand)
            )
        } else {
            format!("To turn it back, {}", own_tag(&stand))
        };
        let said = format!(
            "{reference} now reaches {}; it reached {} before. {mend}",
            self.list(now),
            self.list(was),
        );
        Some((said, false))
    }

    fn entity(&self, id: NodeId) -> Option<&Entity> {
        self.last.get(id)
    }

    fn scoped(&self, id: NodeId) -> bool {
        self.entity(id)
            .is_some_and(|entity| entity.property("target_scope").is_some())
    }

    /// The commands that have `held` reach `was` again, whatever else has its
    /// name.
    fn turn(&self, held: &Reference, was: NodeId) -> String {
        format!(
            "give that one a name of its own and name it here: `set {} name=<another> \
             --with-refs`, then `set {} {}=<another>`",
            self.named(was),
            self.named(held.id.from),
            held.id.key
        )
    }

    /// How to leave one of the several `held` finds for it, which reached
    /// `was`. `--with-refs` takes along what finds the renamed one alone, so
    /// where others are lost to these references too, each needs its own.
    fn part(&self, held: &Reference, was: NodeId) -> String {
        let nodes = match &held.reach {
            Reach::Several(nodes) => &nodes[..],
            _ => &[],
        };
        let token = &held.id.token;
        let mut others = nodes.iter().copied().filter(|&node| node != was);
        let each =
            self.entity(was).is_some() && others.clone().any(|other| self.shared.contains(&other));
        let set = others.next().map_or_else(String::new, |other| {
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
                "A `set` in one linked copy reaches every copy, so `unlink {}` first, then {}",
                shell_word(self.after.descriptor(ObjectId::Group(copy))),
                match each {
                    true => self.turn(held, was),
                    false => format!("give the one there a name of its own{set}"),
                }
            ),
            None if each => format!("To turn it back, {}", self.turn(held, was)),
            None => format!("Give all but one `{token}` a name of its own{set}"),
        }
    }

    fn reference(&self, held: &Reference) -> String {
        let rewritten = self.settled.rewritten(&held.id);
        let rewritten = rewritten.map(|was| format!("`{was}` before --with-refs"));
        let node = held.id.mover;
        let node = node.map(|mover| format!("a node of {}", self.named(mover)));
        let mut said = format!(
            "{}: {} = {}",
            self.named(held.id.from),
            held.id.key,
            held.id.token
        );
        for more in rewritten.iter().chain(&node) {
            let _ = write!(said, ", {more}");
        }
        if rewritten.is_some() || node.is_some() {
            said.push(',');
        }
        said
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
