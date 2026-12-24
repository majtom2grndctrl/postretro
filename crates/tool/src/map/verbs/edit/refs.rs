//! The rename and drop guard. A run that takes a `name`, or a `_tags`
//! token, off every entity that carried it must not leave a map reference
//! naming it: it refuses and lists them, or with `--with-refs` rewrites a
//! rename's references. Each edit records the references it broke, and the
//! last map judges them once: a door and its trigger removed together pass,
//! and so does a reference a later line of a recipe repairs.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use super::chain::Lineage;
use super::{Notes, Session};
use crate::map::document::{Document, Entity, NodeId};
use crate::map::edit::report::objects;
use crate::map::index::Index;
use crate::map::meta::{NAME_KEY, NOTE_CLASS};
use crate::map::query::refs::{holds_token, script_matches, scripts_for};
use crate::map::verbs::json::Json;

const TAGS_KEY: &str = "_tags";

/// A token one entity lost: renamed to `new`, or dropped.
struct Change {
    entity: NodeId,
    old: String,
    new: Option<String>,
}

fn tags(entity: &Entity) -> Vec<&str> {
    entity
        .property(TAGS_KEY)
        .map(|value| value.split(' ').filter(|token| !token.is_empty()).collect())
        .unwrap_or_default()
}

fn name(entity: &Entity) -> Option<&str> {
    entity.property(NAME_KEY).filter(|name| !name.is_empty())
}

/// Whether `entity` answers to `token` by name or by tag.
fn carries(entity: &Entity, token: &str) -> bool {
    name(entity) == Some(token) || tags(entity).contains(&token)
}

/// Every name and tag each entity of `before` no longer carries in
/// `after`. A `_tags` value that loses one token and gains one renames it;
/// any other loss drops it.
fn changes(before: &Document, after: &Document) -> Vec<Change> {
    let mut out = Vec::new();
    let after_by_id = after.entities_by_id();
    for old in &before.entities {
        let new = after_by_id.get(old.id);
        let Some(new) = new else {
            out.extend(name(old).into_iter().chain(tags(old)).map(|token| Change {
                entity: old.id,
                old: token.to_string(),
                new: None,
            }));
            continue;
        };
        if new.shares_body(old) {
            continue;
        }
        if let Some(was) = name(old)
            && name(new) != Some(was)
        {
            out.push(Change {
                entity: old.id,
                old: was.to_string(),
                new: name(new).map(str::to_string),
            });
        }
        let (was, now) = (tags(old), tags(new));
        let gone: Vec<&str> = was.iter().copied().filter(|t| !now.contains(t)).collect();
        let came: Vec<&str> = now.iter().copied().filter(|t| !was.contains(t)).collect();
        let renamed = (gone.len() == 1 && came.len() == 1).then(|| came[0].to_string());
        out.extend(gone.into_iter().map(|token| Change {
            entity: old.id,
            old: token.to_string(),
            new: renamed.clone(),
        }));
    }
    out
}

/// A token one edit took off the entities that carried it.
pub(super) struct Loss {
    /// The line of a recipe that lost it.
    pub(super) line: Option<usize>,
    token: String,
    /// The entities that lost it, each as the edit read it.
    owners: Vec<(NodeId, String)>,
    /// The one new name every owner took, for a rename.
    renamed_to: Option<String>,
    with_refs: bool,
    /// The entity and key of each reference that names it once the edit
    /// ran, when nothing carries it any more.
    broken: Vec<(NodeId, String)>,
}

/// A key value that holds a token.
struct Match<'d> {
    entity: &'d Entity,
    key: &'d str,
    value: &'d str,
}

/// Every key value of `document` that holds `token`: the references, then
/// the values that only hold its text.
fn matches<'d>(document: &'d Document, token: &str) -> (Vec<Match<'d>>, Vec<Match<'d>>) {
    let matches = document.entities.iter().flat_map(|entity| {
        let held = entity.properties.iter();
        held.map(move |(key, value)| Match { entity, key, value })
    });
    matches
        .filter(|held| holds_token(held.value, token))
        .partition(|held| is_reference(held.entity, held.key))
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

/// Whether a match is a reference the guard counts, or text it only lists:
/// `classname`, TrenchBroom's `_tb_*` keys, a `label`, a note's `text`, and
/// an entity's own `name` and `_tags` (those are what the guard tracks).
fn is_reference(entity: &Entity, key: &str) -> bool {
    !(key == "classname"
        || key.starts_with("_tb_")
        || key == "label"
        || key == NAME_KEY
        || key == TAGS_KEY
        || entity.classname() == NOTE_CLASS && key == "text")
}

/// The token `value` holds `old` as, replaced by `new`.
fn rewritten(value: &str, old: &str, new: &str) -> String {
    if value == old {
        return new.to_string();
    }
    value
        .split(' ')
        .map(|token| if token == old { new } else { token })
        .collect::<Vec<_>>()
        .join(" ")
}

/// What the edit took away, each token once, in the order the file lost it,
/// with the references it broke. `--with-refs` rewrites a rename's here.
pub(super) fn losses(session: &mut Session<'_>) -> Vec<Loss> {
    let mut losses: Vec<Loss> = Vec::new();
    let changes = changes(session.run.before, &session.run.doc);
    if changes.is_empty() {
        return losses;
    }
    let objects = objects(&session.index.view);
    for change in changes {
        let owner = objects.get(&change.entity).map_or_else(
            || "an entity".to_string(),
            |&object| session.describe(object),
        );
        let known = losses.iter_mut().find(|loss| loss.token == change.old);
        match known {
            Some(loss) => {
                loss.owners.push((change.entity, owner));
                if loss.renamed_to != change.new {
                    loss.renamed_to = None;
                }
            }
            None => losses.push(Loss {
                line: None,
                token: change.old,
                owners: vec![(change.entity, owner)],
                renamed_to: change.new,
                with_refs: session.common.with_refs,
                broken: Vec::new(),
            }),
        }
    }
    let mut rewrites: Vec<(NodeId, String, String, String)> = Vec::new();
    for loss in &mut losses {
        if carrier(&session.run.doc, &loss.token).is_some() {
            continue;
        }
        let (references, _) = matches(&session.run.doc, &loss.token);
        let places = references.iter().map(|m| (m.entity.id, m.key.to_string()));
        match &loss.renamed_to {
            Some(new) if loss.with_refs => rewrites
                .extend(places.map(|(entity, key)| (entity, key, loss.token.clone(), new.clone()))),
            _ => loss.broken = places.collect(),
        }
    }
    for (id, key, old, new) in rewrites {
        // Each replacement builds on the value the earlier ones left, so a
        // value holding two lost tokens ends with both replaced.
        let held = session.run.entity(id).and_then(|held| held.property(&key));
        let Some(value) = held.map(|held| rewritten(held, &old, &new)) else {
            continue;
        };
        // Rewritten references are edits like any other: the lock holds.
        if let Some(&object) = objects.get(&id) {
            session.lock(object);
        }
        if let Err(reason) = session.run.set_key(id, &key, &value) {
            session.problems.push(reason);
        }
    }
    losses
}

/// What [`judge`] reads.
pub(super) struct Judged<'j> {
    pub(super) map: &'j Path,
    pub(super) before: &'j Index<'j>,
    pub(super) after: &'j Index<'j>,
    pub(super) losses: &'j [Loss],
    /// What each copy the run made is a copy of.
    pub(super) copied: &'j Lineage,
}

/// Judge the last map: for each token its last loss left named and nothing
/// carries now, a problem over the references to it, with a note on every
/// other value that holds a lost token and a warning for each script that
/// names one nothing carries. A reference that named nothing in the first
/// map either is the author's, and passes.
pub(super) fn judge(judged: &Judged<'_>, notes: &mut Notes) -> Vec<String> {
    let Judged {
        before,
        after,
        losses,
        ..
    } = *judged;
    let mut problems: Vec<(usize, String)> = Vec::new();
    if losses.is_empty() {
        return Vec::new();
    }
    let (before_objects, after_objects) = (objects(&before.view), objects(&after.view));
    let describe = |entity: &Entity| -> String {
        let read = before_objects.get(&entity.id);
        let read = read.map(|&object| before.shell_descriptor(object));
        read.or_else(|| {
            let now = after_objects.get(&entity.id);
            now.map(|&object| after.shell_descriptor(object))
        })
        .map_or_else(|| "an entity".to_string(), Cow::into_owned)
    };
    let line = |m: &Match<'_>| format!("{}: {} = {}", describe(m.entity), m.key, m.value);
    let mut scripts = BTreeMap::new();
    // The rename guard proceeds without the mod-script warnings when the
    // manifest does not read; `map refs` and `trenchbroom install` refuse it.
    let _ = scripts_for(judged.map, before, &mut scripts);

    let mut tokens: Vec<&str> = Vec::new();
    for loss in losses {
        if !tokens.contains(&loss.token.as_str()) {
            tokens.push(&loss.token);
        }
    }
    let first = before.view.document;
    let first_by_id = first.entities_by_id();
    for token in tokens {
        // What carried it at the start carries it again: nothing was lost.
        let carried = carriers(first, token);
        if !carried.is_empty() && carried == carriers(after.view.document, token) {
            continue;
        }
        let (references, others) = matches(after.view.document, token);
        // A classname is never a name; one line says how many matched.
        let classnames = others.iter().filter(|m| m.key == "classname").count();
        if classnames > 0 {
            notes.notes.push(format!(
                "left {classnames} classname value(s) `{token}` (not a reference)"
            ));
        }
        for m in others.iter().filter(|m| m.key != "classname") {
            notes
                .notes
                .push(format!("left {} (not a reference)", line(m)));
        }
        if let Some(carrier) = carrier(after.view.document, token) {
            let still = describe(carrier);
            for m in &references {
                notes.notes.push(format!(
                    "left {}: `{token}` is still carried by {still}",
                    line(m)
                ));
            }
            continue;
        }
        // As the first map's agent knows them, where it held them.
        let owners = |lost: &mut dyn Iterator<Item = &Loss>| {
            let mut named: Vec<String> = Vec::new();
            for (id, then) in lost.flat_map(|loss| &loss.owners) {
                let read = before_objects.get(id);
                let owner = read.map_or_else(
                    || then.clone(),
                    |&object| before.shell_descriptor(object).into_owned(),
                );
                if !named.contains(&owner) {
                    named.push(owner);
                }
            }
            named.join(", ")
        };
        for row in &script_matches(&scripts, token) {
            notes.warnings.push(format!(
                "warning: script {} still names `{token}`, which {} no longer carries",
                script_line(row),
                owners(&mut losses.iter().filter(|loss| loss.token == token))
            ));
        }
        // The edit that took it off the last entity to carry it answers for
        // what still names it, and for what a later line made name it. Where
        // that edit left nothing naming it, a reference made since is the
        // author's, as in runs alone.
        let mut lost = losses.iter().enumerate().rev();
        let last = lost.find(|(_, loss)| loss.token == token);
        let Some((place, loss)) = last.filter(|(_, loss)| !loss.broken.is_empty()) else {
            continue;
        };
        let mut left = Left::default();
        for m in &references {
            let read = first_by_id.get(m.entity.id);
            let read = read.and_then(|entity| entity.property(m.key));
            if carried.is_empty() && read.is_some_and(|value| holds_token(value, token)) {
                continue;
            }
            let id = m.entity.id;
            let held: Vec<NodeId> = std::iter::once(id)
                .chain(judged.copied.sources(id))
                .collect();
            let mut broken = loss.broken.iter();
            if broken.any(|(entity, key)| held.contains(entity) && key == m.key) {
                left.broken.push(line(m));
            } else {
                left.made.push(line(m));
            }
        }
        if !(left.broken.is_empty() && left.made.is_empty()) {
            let owners = owners(&mut std::iter::once(loss));
            problems.push((place, loss.problem(&owners, &left)));
        }
    }
    problems.sort_by_key(|(place, _)| *place);
    problems.into_iter().map(|(_, problem)| problem).collect()
}

/// References to a token nothing carries, each a line of the refusal.
#[derive(Default)]
struct Left {
    /// Those the loss broke.
    broken: Vec<String>,
    /// Those a later line made.
    made: Vec<String>,
}

impl Loss {
    /// The refusal over what `left` lists.
    fn problem(&self, owners: &str, left: &Left) -> String {
        let token = &self.token;
        let mut problem = match self.line {
            Some(line) => format!("line {line}: "),
            None => String::new(),
        };
        let _ = match &self.renamed_to {
            Some(new) => write!(
                problem,
                "renaming `{token}` to `{new}` on {owners} leaves map references naming it"
            ),
            None => write!(
                problem,
                "{owners} no longer carries `{token}`, and map references still name it"
            ),
        };
        for reference in left.broken.iter().chain(&left.made) {
            let _ = write!(problem, "\n    {reference}");
        }
        if !left.broken.is_empty() {
            problem.push_str(match (&self.renamed_to, self.with_refs) {
                (Some(_), _) => "\n    pass --with-refs to rewrite them",
                (None, true) => "\n    --with-refs rewrites a rename's references, never a drop's",
                (None, false) => "\n    change or remove them in the same run, or keep the name",
            });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewriting_replaces_whole_tokens_only() {
        assert_eq!(rewritten("door", "door", "gate"), "gate");
        assert_eq!(rewritten("door doorway", "door", "gate"), "gate doorway");
        assert_eq!(rewritten("a door b", "door", "gate"), "a gate b");
    }
}
