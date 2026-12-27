//! The judgement on the last map: which references an edit's renames and
//! removals still leave broken, and what the run says of the rest.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

use super::settled::is_nothing;
use super::{Broken, Did, Loss, Settled, finds_any};
use crate::map::document::{Document, Entity, NodeId};
use crate::map::edit::report::objects;
use crate::map::fgd::Definitions;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::query::refs::{
    carries, holds_token, name, script_line, script_matches, scripts_for,
};
use crate::map::references::{Id, Reach, Reads, References, naming};
use crate::map::verbs::edit::chain::Lineage;
use crate::map::verbs::edit::redirects::listed;
use crate::map::verbs::edit::session::Notes;
use crate::map::view::ObjectId;

/// What [`judge`] reads.
pub(in crate::map::verbs::edit) struct Judged<'j> {
    pub(in crate::map::verbs::edit) map: &'j Path,
    pub(in crate::map::verbs::edit) before: &'j Index<'j>,
    pub(in crate::map::verbs::edit) after: &'j Index<'j>,
    pub(in crate::map::verbs::edit) definitions: &'j Definitions,
    /// Every reference of the first map, and of the last.
    pub(in crate::map::verbs::edit) read: &'j References,
    pub(in crate::map::verbs::edit) now: &'j References,
    /// What each reference first reached.
    pub(in crate::map::verbs::edit) settled: &'j Settled,
    pub(in crate::map::verbs::edit) losses: &'j [Loss],
    /// The references a prefab instance's protected values decide, which
    /// `prefab::values` judges.
    pub(in crate::map::verbs::edit) by_values: &'j HashSet<Id>,
    /// What each copy the run made is a copy of.
    pub(in crate::map::verbs::edit) copied: &'j Lineage,
}

/// Judge the last map: a problem for each edit over the references it broke
/// and no later one mended, and over those a later line made to a name it
/// took; with a note on every other value that holds a lost token, and a
/// warning for each script that names one nothing carries. A reference that
/// found nothing in the first map either is the author's, and passes.
pub(in crate::map::verbs::edit) fn judge(judged: &Judged<'_>, notes: &mut Notes) -> Vec<String> {
    let losses = judged.losses;
    if losses.is_empty() {
        return Vec::new();
    }
    let names = Names {
        before: judged.before,
        after: judged.after,
        read: objects(&judged.before.view),
        now: objects(&judged.after.view),
    };
    let mut left: Vec<Left> = losses.iter().map(|_| Left::default()).collect();
    // The last edit to break a reference answers for it, one that took a name
    // away before one that gave it.
    let mut told: HashSet<Id> = HashSet::new();
    let answering = || losses.iter().enumerate().rev();
    let lost = answering().filter(|(_, loss)| loss.did != Did::Took);
    let took = answering().filter(|(_, loss)| loss.did == Did::Took);
    for (place, loss) in lost.chain(took) {
        let left = &mut left[place];
        for held in &loss.broken {
            if judged.by_values.contains(&held.id) {
                told.insert(held.id.clone());
                continue;
            }
            let Some(reach) = judged.still_broken(loss, held, &names) else {
                continue;
            };
            if judged.never_found(&held.id) || !told.insert(held.id.clone()) {
                continue;
            }
            left.broken.push(names.reference(judged, &held.id, &reach));
            left.mends.push(names.mend(judged, loss, &held.id));
            match judged.first_target(held) {
                Some(first) if loss.did == Did::Took => left.reached.push(first),
                _ => left.reached.extend(&held.was),
            }
        }
    }
    let mut scripts = BTreeMap::new();
    // The rename guard proceeds without the mod-script warnings when the
    // manifest does not read; `map refs` and `trenchbroom install` refuse it.
    let _ = scripts_for(judged.map, judged.before, &mut scripts);
    let mut tokens: Vec<&str> = Vec::new();
    for loss in losses.iter().filter(|loss| loss.did != Did::Took) {
        if !tokens.contains(&loss.token.as_str()) {
            tokens.push(&loss.token);
        }
    }
    for token in tokens {
        judged.other_values(token, &names, notes);
        if carrier(judged.after.view.document, token).is_some() {
            continue;
        }
        let of_token = || {
            let taken = losses.iter().enumerate();
            taken.filter(|(_, loss)| loss.did != Did::Took && loss.token == token)
        };
        for row in &script_matches(&scripts, token) {
            let owners = of_token().flat_map(|(_, loss)| &loss.owners);
            notes.warnings.push(format!(
                "warning: script {} still names `{token}`, which {} no longer carries",
                script_line(row),
                names.owners(owners)
            ));
        }
        // The edit that took it off the last entity to carry it answers for
        // what a later line made name it too. Where that edit left nothing
        // naming it, such a reference is the author's, as in runs alone.
        if let Some((place, _)) = of_token().next_back().filter(|(_, loss)| loss.broke) {
            left[place].made = judged.made(token, &told, &names);
        }
    }
    losses
        .iter()
        .zip(&left)
        .filter(|(_, left)| !(left.broken.is_empty() && left.made.is_empty()))
        .map(|(loss, left)| loss.problem(&names, left))
        .collect()
}

impl Judged<'_> {
    /// What a reference `loss` broke comes to in the last map, where it is
    /// still broken. One the first map holds is judged by what it reached
    /// there and what stands now, not by the lines between, which can come to
    /// the same map in another order.
    fn still_broken(&self, loss: &Loss, held: &Broken, names: &Names<'_>) -> Option<Reach> {
        let reach = self.comes_to(held)?;
        let targets = reach.targets();
        let broken = if !held.reads.names_one() {
            targets.is_empty()
        } else if let Some(first) = self.first_target(held) {
            match loss.did {
                _ if targets.contains(&first) => false,
                // While its target keeps the name, only another that took the
                // name is the guard's to refuse.
                Did::Took if self.names(first, |name| self.settled.said(&held.id, name)) => {
                    finds_any(&reach, |found| self.took_name(found, held))
                }
                Did::Lost { .. } if self.names(first, |name| name == held.id.token) => false,
                // Several of which none is what it fell back to are a later
                // line's doing: `redirects` warns that the build refuses them.
                _ => {
                    let several = matches!(reach, Reach::Several(_));
                    let fell_back = |found| self.fell_back(found, first, held, &reach, names);
                    targets.is_empty() && !several || finds_any(&reach, fell_back)
                }
            }
        } else {
            // One the run made, or a copy: what it reaches now and did not
            // when it broke is a later line's gift.
            let again = !self.is_copy(held) && self.settled.reach(&held.id) == Some(&reach);
            targets.is_empty() || reach == held.left && !again
        };
        broken.then_some(reach)
    }

    /// What `held` comes to in the last map.
    fn comes_to(&self, held: &Broken) -> Option<Reach> {
        if held.reads != Reads::Node {
            return match self.now.get(&held.id) {
                Some(now) => Some(now.reach.clone()),
                None => held.reads.by_text().then_some(Reach::Missing),
            };
        }
        let mover = |mover: NodeId| {
            let mut sources = self.copied.sources(mover);
            held.id.mover == Some(mover) || sources.any(|source| held.id.mover == Some(source))
        };
        let mut now = self.now.iter();
        let now = now.find(|now| {
            now.id.from == held.id.from
                && now.id.key == held.id.key
                && now.id.token == held.id.token
                && now.id.mover.is_some_and(mover)
        });
        now.map(|now| now.reach.clone())
    }

    /// The one target `held` had in the first map, where that map holds it.
    fn first_target(&self, held: &Broken) -> Option<NodeId> {
        let origin = self.origin(held);
        let read = self.read.get(origin).filter(|_| !self.is_copy(held))?;
        match read.reach {
            Reach::One(first) => Some(first),
            _ => None,
        }
    }

    /// What `held` was known by before the run rewrote it. One that names one
    /// target states one name.
    fn origin<'h>(&'h self, held: &'h Broken) -> &'h Id {
        &self.settled.origins(&held.id)[0]
    }

    fn is_copy(&self, held: &Broken) -> bool {
        self.origin(held).from != held.id.from
    }

    /// Whether `node` ends the run with a name that `is` holds for.
    fn names(&self, node: NodeId, is: impl Fn(&str) -> bool) -> bool {
        name_in(self.after.view.document, node).is_some_and(is)
    }

    /// Whether the first map holds `node` without the name `held` stated
    /// there. One the run added is no rename.
    fn took_name(&self, node: NodeId, held: &Broken) -> bool {
        let first = self.before.view.document;
        first.entity_position(node).is_some()
            && name_in(first, node) != Some(self.origin(held).token.as_str())
    }

    /// Whether `held` came to `node` only for want of `first`, its own target:
    /// `node` had the name all along, and the run neither brought the two
    /// together nor took `held` away from `first`.
    fn fell_back(
        &self,
        node: NodeId,
        first: NodeId,
        held: &Broken,
        reach: &Reach,
        names: &Names<'_>,
    ) -> bool {
        let name = name_in(self.before.view.document, node);
        if !name.is_some_and(|name| self.settled.said(&held.id, name)) {
            return false;
        }
        // A node is found by its mover's path, not by where it stands.
        if held.reads == Reads::Node {
            return *reach == held.left;
        }
        let from = held.id.from;
        let shared = |around: &dyn Fn(NodeId) -> Vec<NodeId>, node: NodeId| {
            let (mut shared, other) = (around(from), around(node));
            shared.retain(|group| other.contains(group));
            shared
        };
        let was = |node: NodeId| names.around_before(node);
        let now = |node: NodeId| names.around_after(node);
        let still = now(from);
        let own = shared(&was, first);
        own.iter().all(|group| still.contains(group)) && shared(&was, node) == shared(&now, node)
    }

    /// Whether the first map holds the reference `id`, or what it is a copy
    /// of, and it found nothing there.
    fn never_found(&self, id: &Id) -> bool {
        let first = self.before.view.document;
        self.settled.origins(id).iter().all(|id| {
            let from = first.entity_position(id.from);
            let value = from.and_then(|at| first.entities[at].property(&id.key));
            let read = || self.read.get(id).map(|read| &read.reach);
            value.is_some_and(|value| holds_token(value, &id.token))
                && read().is_none_or(is_nothing)
        })
    }

    /// The references to `token`, which nothing carries, that no edit broke:
    /// a later line made them.
    fn made(&self, token: &str, told: &HashSet<Id>, names: &Names<'_>) -> Vec<String> {
        let stated = naming(self.after.view.document, self.definitions, token);
        let mut made = Vec::new();
        for (from, key, reads) in stated {
            let id = Id {
                from: from.id,
                key: key.to_string(),
                token: token.to_string(),
                mover: None,
            };
            let found = self.now.get(&id);
            // A `checkpoint` may be a script's, and a node its mover's.
            if matches!(reads, Reads::Seam | Reads::Node)
                || found.is_some_and(|now| !now.reach.targets().is_empty())
                || told.contains(&id)
                || self.never_found(&id)
            {
                continue;
            }
            made.push(names.reference(self, &id, &Reach::Missing));
        }
        made
    }

    /// Note each value of the last map that holds a token an edit took and
    /// is no reference to it, and each reference to a tag that lost one of
    /// several that carry it.
    fn other_values(&self, token: &str, names: &Names<'_>, notes: &mut Notes) {
        let first = self.before.view.document;
        let last = self.after.view.document;
        let carried = carriers(first, token);
        // What carried it at the start carries it again: nothing was lost.
        if !carried.is_empty() && carried == carriers(last, token) {
            return;
        }
        let stated = naming(last, self.definitions, token);
        let refers = |entity: &Entity, key: &str| {
            let mut stated = stated.iter();
            stated.any(|(from, named, _)| from.id == entity.id && *named == key)
        };
        let mut classnames = 0;
        let mut others = Vec::new();
        for entity in &last.entities {
            for (key, value) in &entity.properties {
                if !holds_token(value, token) || refers(entity, key) {
                    continue;
                }
                // A classname is never a name; one line says how many.
                if key == "classname" {
                    classnames += 1;
                    continue;
                }
                let from = names.of(entity.id);
                others.push(format!("left {from}: {key} = {value} (not a reference)"));
            }
        }
        if classnames > 0 {
            notes.notes.push(format!(
                "left {classnames} classname value(s) `{token}` (not a reference)"
            ));
        }
        notes.notes.extend(others);
        let lost = self.losses.iter().filter(|loss| loss.token == token);
        let owners: Vec<NodeId> = lost
            .flat_map(|loss| loss.owners.iter().map(|(owner, _)| *owner))
            .collect();
        for (from, key, _) in stated {
            let id = Id {
                from: from.id,
                key: key.to_string(),
                token: token.to_string(),
                mover: None,
            };
            // `redirects` tells of one the run rewrote.
            if self.settled.rewritten(&id).is_some() {
                continue;
            }
            let (Some(read), Some(now)) = (self.read.get(&id), self.now.get(&id)) else {
                continue;
            };
            let (was, now) = (read.reach.targets(), now.reach.targets());
            if read.reads.names_one() || !was.iter().any(|was| owners.contains(was)) {
                continue;
            }
            if let Some(&still) = now.first() {
                let value = from.property(key).unwrap_or_default();
                notes.notes.push(format!(
                    "left {}: {key} = {value}: `{token}` is still carried by {}",
                    names.of(from.id),
                    names.of(still)
                ));
            }
        }
    }
}

fn name_in(document: &Document, node: NodeId) -> Option<&str> {
    let at = document.entity_position(node)?;
    name(&document.entities[at]).map(str::trim)
}

/// The entities of `document` that answer to `token`.
fn carriers(document: &Document, token: &str) -> BTreeSet<NodeId> {
    let entities = document.entities.iter();
    entities
        .filter(|entity| carries(entity, token))
        .map(|entity| entity.id)
        .collect()
}

fn carrier<'d>(document: &'d Document, token: &str) -> Option<&'d Entity> {
    let mut entities = document.entities.iter();
    entities.find(|entity| carries(entity, token))
}

fn groups_around(index: &Index<'_>, object: Option<&ObjectId>) -> Vec<NodeId> {
    let view = &index.view;
    let groups = object.into_iter();
    let groups = groups.flat_map(|&object| view.enclosing_groups(object));
    groups
        .filter_map(|group| view.node_of(ObjectId::Group(group)))
        .collect()
}

/// Entities by the address the reader of a message finds them at: the first
/// map's where it holds them, since a refusal writes nothing.
struct Names<'j> {
    before: &'j Index<'j>,
    after: &'j Index<'j>,
    read: HashMap<NodeId, ObjectId>,
    now: HashMap<NodeId, ObjectId>,
}

impl Names<'_> {
    fn known(&self, id: NodeId) -> Option<String> {
        let read = self.read.get(&id);
        let read = read.map(|&object| self.before.shell_descriptor(object));
        read.or_else(|| {
            let now = self.now.get(&id);
            now.map(|&object| self.after.shell_descriptor(object))
        })
        .map(Cow::into_owned)
    }

    fn of(&self, id: NodeId) -> String {
        self.known(id).unwrap_or_else(|| "an entity".to_string())
    }

    /// The groups around `node` in the first map, the innermost first.
    fn around_before(&self, node: NodeId) -> Vec<NodeId> {
        groups_around(self.before, self.read.get(&node))
    }

    fn around_after(&self, node: NodeId) -> Vec<NodeId> {
        groups_around(self.after, self.now.get(&node))
    }

    /// Each of `owners` once, one no map here holds as the edit read it.
    fn owners<'o>(&self, owners: impl Iterator<Item = &'o (NodeId, String)>) -> String {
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
        named.join(", ")
    }

    /// The reference `id`, and what it comes to.
    fn reference(&self, judged: &Judged<'_>, id: &Id, reach: &Reach) -> String {
        let last = judged.after.view.document;
        let from = last.entity_position(id.from).map(|at| &last.entities[at]);
        let value = from.and_then(|from| from.property(&id.key));
        let value = value.unwrap_or(&id.token);
        let finds = match reach {
            Reach::Missing | Reach::All(_) => String::new(),
            Reach::One(found) => format!("; it now finds {}", self.of(*found)),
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
        let rewritten = judged
            .settled
            .rewritten(id)
            .map_or_else(String::new, |was| format!(", `{was}` before --with-refs"));
        format!(
            "{}: {} = {value}{rewritten}{mover}{finds}",
            self.of(id.from),
            id.key
        )
    }

    /// The command that gives the reference `id` the name `loss` left in its
    /// token's stead, or takes the token out.
    fn mend(&self, judged: &Judged<'_>, loss: &Loss, id: &Id) -> String {
        let last = judged.after.view.document;
        let from = last.entity_position(id.from).map(|at| &last.entities[at]);
        let value = from.and_then(|from| from.property(&id.key));
        let renamed = match &loss.did {
            Did::Lost { renamed_to } => renamed_to.as_deref(),
            Did::Took => None,
        };
        let tokens = value.unwrap_or(&id.token).split_whitespace();
        let tokens = tokens.filter_map(|token| match token == id.token {
            true => renamed,
            false => Some(token),
        });
        let value = tokens.collect::<Vec<_>>().join(" ");
        let (from, key) = (self.of(id.from), &id.key);
        match value.is_empty() {
            true => format!("`unset {from} {key}`"),
            false => format!("`set {from} {}`", shell_word(&format!("{key}={value}"))),
        }
    }
}

/// References one edit leaves broken, each a line of the refusal.
#[derive(Default)]
struct Left {
    /// Those it broke.
    broken: Vec<String>,
    /// For each, the command that has it name what is there after the edit.
    mends: Vec<String>,
    /// What they reached.
    reached: Vec<NodeId>,
    /// Those a later line made.
    made: Vec<String>,
}

impl Loss {
    /// The refusal over what `left` lists.
    fn problem(&self, names: &Names<'_>, left: &Left) -> String {
        let token = &self.token;
        let mut problem = match self.line {
            Some(line) => format!("line {line}: "),
            None => String::new(),
        };
        // Of the entities that lost the name, those a broken reference had.
        let reached = |owner: &&(NodeId, String)| {
            self.did == Did::Took || left.reached.is_empty() || left.reached.contains(&owner.0)
        };
        let owners = names.owners(self.owners.iter().filter(reached));
        let _ = match &self.did {
            Did::Lost {
                renamed_to: Some(new),
            } => write!(
                problem,
                "renaming `{token}` to `{new}` on {owners} leaves map references naming it"
            ),
            Did::Lost { renamed_to: None } => write!(
                problem,
                "{owners} no longer carries `{token}`, and map references still name it"
            ),
            Did::Took => write!(
                problem,
                "naming {owners} `{token}` takes map references from what they reached, {}",
                listed(&once_each(&left.reached), |node| names.of(node))
            ),
        };
        for reference in left.broken.iter().chain(&left.made) {
            let _ = write!(problem, "\n    {reference}");
        }
        if !left.broken.is_empty() {
            problem.push_str("\n    ");
            problem.push_str(&self.way_out(names, left));
        }
        if !left.made.is_empty() {
            let _ = write!(
                problem,
                "\n    a later line made {}: name there what the map still holds",
                left.made.join(", ")
            );
        }
        problem
    }

    fn way_out(&self, names: &Names<'_>, left: &Left) -> String {
        if let (true, Did::Lost { renamed_to }) = (self.rebuilds, &self.did) {
            let mends = left.mends.join(" and ");
            return match renamed_to {
                Some(new) => format!(
                    "keep the name in the prefab, or {mends} first, which names `{new}` there"
                ),
                None => format!(
                    "keep the name in the prefab, or {mends} first, which drops the reference"
                ),
            };
        }
        match (&self.did, self.with_refs) {
            (
                Did::Lost {
                    renamed_to: Some(_),
                },
                false,
            ) => "pass --with-refs to rewrite them".to_string(),
            (
                Did::Lost {
                    renamed_to: Some(new),
                },
                true,
            ) => format!(
                "--with-refs would not keep them on what they reached: give it a name nothing \
                 else there has, or rename every node they name to `{new}` in one `set --all`"
            ),
            (Did::Lost { renamed_to: None }, true) => {
                "--with-refs rewrites a rename's references, never a drop's".to_string()
            }
            (Did::Lost { renamed_to: None }, false) => {
                "change or remove them in the same run, or keep the name".to_string()
            }
            (Did::Took, _) => {
                let first = left.reached.first().map(|&node| names.of(node));
                format!(
                    "give it another name, or first `set {} name=<another> --with-refs`",
                    first.unwrap_or_default()
                )
            }
        }
    }
}

fn once_each(nodes: &[NodeId]) -> Vec<NodeId> {
    let mut seen = HashSet::new();
    let nodes = nodes.iter().copied();
    nodes.filter(|&node| seen.insert(node)).collect()
}
