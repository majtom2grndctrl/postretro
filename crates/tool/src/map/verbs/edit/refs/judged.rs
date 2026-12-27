//! The judgement on the last map: which references an edit's renames and
//! removals still leave broken, and what the run says of the rest.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

use super::{Broken, Did, Loss};
use crate::map::document::{Document, Entity, NodeId};
use crate::map::edit::report::objects;
use crate::map::fgd::Definitions;
use crate::map::index::Index;
use crate::map::query::refs::{carries, holds_token, script_matches, scripts_for};
use crate::map::references::{Id, Reach, Reads, References, naming};
use crate::map::verbs::edit::chain::Lineage;
use crate::map::verbs::edit::redirects::listed;
use crate::map::verbs::edit::session::Notes;
use crate::map::verbs::json::Json;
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
    pub(in crate::map::verbs::edit) losses: &'j [Loss],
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
    // The last edit to break a reference answers for it.
    let mut told: HashSet<Id> = HashSet::new();
    for (loss, left) in losses.iter().zip(&mut left).rev() {
        for held in &loss.broken {
            let Some(reach) = judged.still_broken(held) else {
                continue;
            };
            if judged.never_found(&held.id) || !told.insert(held.id.clone()) {
                continue;
            }
            left.broken.push(names.reference(judged, &held.id, &reach));
            left.reached.extend(&held.was);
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
    /// What a reference an edit broke comes to in the last map, where it is
    /// still without a target of its own. One it reaches now that it did not
    /// when it broke is a later line's gift, and mends it.
    fn still_broken(&self, held: &Broken) -> Option<Reach> {
        let reach = match held.reads {
            Reads::Node => {
                let mut nodes = self.now.iter().filter(|now| {
                    let mover = |mover: NodeId| {
                        now.id.mover == Some(mover)
                            || now.id.mover.is_some_and(|now| {
                                self.copied.sources(now).any(|source| source == mover)
                            })
                    };
                    now.id.from == held.id.from
                        && now.id.key == held.id.key
                        && now.id.token == held.id.token
                        && held.id.mover.is_some_and(mover)
                });
                nodes.next()?.reach.clone()
            }
            reads => match self.now.get(&held.id) {
                Some(now) => now.reach.clone(),
                None if reads.by_text() => Reach::Missing,
                None => return None,
            },
        };
        let mended = !reach.targets().is_empty() && reach != held.left;
        (!mended).then_some(reach)
    }

    /// Whether the first map holds the same reference and it found nothing
    /// there.
    fn never_found(&self, id: &Id) -> bool {
        let first = self.before.view.document;
        let from = first
            .entity_position(id.from)
            .map(|at| &first.entities[at])
            .and_then(|from| from.property(&id.key));
        if !from.is_some_and(|value| holds_token(value, &id.token)) {
            return false;
        }
        let read = self.read.get(id).map(|read| &read.reach);
        read.is_none_or(|reach| match reach {
            Reach::Missing => true,
            Reach::All(found) => found.is_empty(),
            Reach::One(_) | Reach::Several(_) | Reach::OtherCopy(_) => false,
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
        format!("{}: {} = {value}{mover}{finds}", self.of(id.from), id.key)
    }
}

/// References one edit leaves broken, each a line of the refusal.
#[derive(Default)]
struct Left {
    /// Those it broke.
    broken: Vec<String>,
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

/// `file:line: text` of a script match row.
fn script_line(row: &Json) -> String {
    let Json::Object(fields) = row else {
        return String::new();
    };
    let field = |key: &str| {
        fields
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| match value {
                Json::Str(text) => text.clone(),
                Json::Int(number) => number.to_string(),
                _ => String::new(),
            })
            .unwrap_or_default()
    };
    format!("{}:{}: {}", field("file"), field("line"), field("text"))
}
