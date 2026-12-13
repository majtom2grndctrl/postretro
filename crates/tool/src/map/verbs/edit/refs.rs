//! The rename and drop guard. A run that takes a `name`, or a `_tags`
//! token, off every entity that carried it must not leave a map reference
//! naming it: it refuses and lists them, or with `--with-refs` rewrites a
//! rename's references. The guard reads the result the whole run leaves,
//! so removing a door and its trigger together passes.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

use super::{Common, Notes, check_lock};
use crate::map::document::{Document, Entity, NodeId};
use crate::map::edit::Transaction;
use crate::map::edit::lock::Locks;
use crate::map::edit::report::objects;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::meta::{NAME_KEY, NOTE_CLASS};
use crate::map::query::refs::{holds_token, script_matches, scripts_for};
use crate::map::verbs::json::Json;

const TAGS_KEY: &str = "_tags";

/// A token one entity lost: renamed to `new`, or dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Lost {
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
fn lost(before: &Document, after: &Document) -> Vec<Lost> {
    let mut out = Vec::new();
    let after_by_id = after.entities_by_id();
    for old in &before.entities {
        let new = after_by_id.get(&old.id).copied();
        let Some(new) = new else {
            out.extend(name(old).into_iter().chain(tags(old)).map(|token| Lost {
                entity: old.id,
                old: token.to_string(),
                new: None,
            }));
            continue;
        };
        if let Some(was) = name(old)
            && name(new) != Some(was)
        {
            out.push(Lost {
                entity: old.id,
                old: was.to_string(),
                new: name(new).map(str::to_string),
            });
        }
        let (was, now) = (tags(old), tags(new));
        let gone: Vec<&str> = was.iter().copied().filter(|t| !now.contains(t)).collect();
        let came: Vec<&str> = now.iter().copied().filter(|t| !was.contains(t)).collect();
        let renamed = (gone.len() == 1 && came.len() == 1).then(|| came[0].to_string());
        out.extend(gone.into_iter().map(|token| Lost {
            entity: old.id,
            old: token.to_string(),
            new: renamed.clone(),
        }));
    }
    out
}

/// A key value in the result that holds a lost token.
struct Match {
    entity: NodeId,
    key: String,
    value: String,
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

/// Check the run's result for references to every token it took away;
/// refuse, list, or rewrite them, and warn of script matches.
#[allow(clippy::too_many_arguments)]
pub(super) fn guard(
    run: &mut Transaction<'_>,
    before: &Index<'_>,
    map: &Path,
    locks: &Locks,
    common: &Common,
    notes: &mut Notes,
    problems: &mut Vec<String>,
) {
    let lost = lost(run.before, &run.doc);
    if lost.is_empty() {
        return;
    }
    // Every token once, in the order the file lost it.
    let mut tokens: Vec<(&str, Vec<&Lost>)> = Vec::new();
    for change in &lost {
        match tokens.iter_mut().find(|(token, _)| *token == change.old) {
            Some((_, changes)) => changes.push(change),
            None => tokens.push((&change.old, vec![change])),
        }
    }
    let before_objects = objects(&before.view);
    let after = Index::build(&run.doc);
    let after_objects = objects(&after.view);
    let describe = |id: NodeId| -> String {
        let named = before_objects
            .get(&id)
            .map(|&object| before.descriptor(object))
            .or_else(|| {
                after_objects
                    .get(&id)
                    .map(|&object| after.descriptor(object))
            });
        named.map_or_else(
            || "an entity".to_string(),
            |text| shell_word(text).into_owned(),
        )
    };
    let mut scripts = BTreeMap::new();
    // The rename guard proceeds without the mod-script warnings when the
    // manifest does not read; `map refs` and `trenchbroom install` refuse it.
    let _ = scripts_for(map, before, &mut scripts);

    let mut rewrites: Vec<(NodeId, String, String, String)> = Vec::new();
    for (token, changes) in tokens {
        let owners: Vec<String> = changes.iter().map(|c| describe(c.entity)).collect();
        let owners = owners.join(", ");
        let renamed_to = changes[0].new.clone().filter(|new| {
            changes
                .iter()
                .all(|c| c.new.as_deref() == Some(new.as_str()))
        });
        let carrier = run
            .doc
            .entities
            .iter()
            .find(|entity| carries(entity, token));
        let matches: Vec<Match> = run
            .doc
            .entities
            .iter()
            .flat_map(|entity| {
                entity
                    .properties
                    .iter()
                    .filter(|(_, value)| holds_token(value, token))
                    .map(|(key, value)| Match {
                        entity: entity.id,
                        key: key.clone(),
                        value: value.clone(),
                    })
            })
            .collect();
        let entity_of = |id: NodeId| run.doc.entities.iter().find(|entity| entity.id == id);
        let (references, others): (Vec<&Match>, Vec<&Match>) = matches
            .iter()
            .partition(|m| entity_of(m.entity).is_some_and(|entity| is_reference(entity, &m.key)));
        let line = |m: &Match| format!("{}: {} = {}", describe(m.entity), m.key, m.value);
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
        if let Some(carrier) = carrier {
            let still = describe(carrier.id);
            for m in &references {
                notes.notes.push(format!(
                    "left {}: `{token}` is still carried by {still}",
                    line(m)
                ));
            }
            continue;
        }
        let script_lines = script_matches(&scripts, token);
        for row in &script_lines {
            notes.warnings.push(format!(
                "warning: script {} still names `{token}`, which {owners} no longer carries",
                script_line(row)
            ));
        }
        if references.is_empty() {
            continue;
        }
        match (&renamed_to, common.with_refs) {
            (Some(new), true) => {
                for m in &references {
                    rewrites.push((m.entity, m.key.clone(), token.to_string(), new.clone()));
                }
            }
            _ => {
                let mut problem = match &renamed_to {
                    Some(new) => format!(
                        "renaming `{token}` to `{new}` on {owners} leaves map references naming it"
                    ),
                    None => format!(
                        "{owners} no longer carries `{token}`, and map references still name it"
                    ),
                };
                for m in &references {
                    let _ = write!(problem, "\n    {}", line(m));
                }
                problem.push_str(match (&renamed_to, common.with_refs) {
                    (Some(_), _) => "\n    pass --with-refs to rewrite them",
                    (None, true) => {
                        "\n    --with-refs rewrites a rename's references, never a drop's"
                    }
                    (None, false) => {
                        "\n    change or remove them in the same run, or keep the name"
                    }
                });
                problems.push(problem);
            }
        }
    }
    // Release the borrow of `run.doc` so `run.set_key` can mutate it below.
    drop(after);

    // Rewritten references are edits like any other: the lock holds.
    let mut checked = HashSet::new();
    for (id, key, old, new) in rewrites {
        // Each replacement builds on the value the earlier ones left, so a
        // value holding two lost tokens ends with both replaced.
        let Some(current) = run
            .doc
            .entities
            .iter()
            .find(|entity| entity.id == id)
            .and_then(|entity| entity.property(&key))
            .map(str::to_string)
        else {
            continue;
        };
        let value = rewritten(&current, &old, &new);
        if checked.insert(id)
            && let Some(&object) = before_objects.get(&id)
        {
            check_lock(locks, before, object, common, notes, problems);
        }
        if let Err(reason) = run.set_key(id, &key, &value) {
            problems.push(reason);
        }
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
