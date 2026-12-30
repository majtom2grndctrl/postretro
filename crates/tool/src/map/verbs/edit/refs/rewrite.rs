//! `--with-refs`: each reference that reached a renamed entity takes its new
//! name. A rewrite inside a linked copy is an edit there like any other.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{HashMap, HashSet};

use crate::map::blocked::Blocked;
use crate::map::document::NodeId;
use crate::map::edit::report::objects;
use crate::map::references::Id;
use crate::map::verbs::edit::Session;
use crate::map::verbs::edit::linked::Place;
use crate::map::verbs::edit::linked_keys::protected_keys;

/// The new names `--with-refs` wrote, by the value that stated each: its
/// `mover` is `None`, since a node named on several movers is one value.
#[derive(Default)]
pub(in crate::map::verbs::edit) struct Rewrites(HashMap<Id, String>);

impl Rewrites {
    pub(super) fn insert(&mut self, id: &Id, new: String) {
        self.0.insert(value(id), new);
    }

    /// The name that took the place of the one `id` states.
    pub(super) fn of(&self, id: &Id) -> Option<&String> {
        self.0.get(&value(id))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The value that states `id`.
fn value(id: &Id) -> Id {
    Id {
        mover: None,
        ..id.clone()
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

/// Give each reference of `order` that `rewrites` names its new name.
pub(super) fn rewrite<'r>(
    session: &mut Session<'_>,
    order: impl Iterator<Item = &'r Id>,
    rewrites: &Rewrites,
) {
    let objects = objects(&session.index.view);
    let mut done = HashSet::new();
    let mut written: Vec<(NodeId, &str)> = Vec::new();
    for id in order {
        let Some(new) = rewrites.of(id).filter(|_| done.insert(value(id))) else {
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
        match session.run.set_key(id.from, &id.key, &value) {
            Ok(_) => written.push((id.from, &id.key)),
            Err(reason) => session.problems.push(reason),
        }
    }
    let parted = parted(session, &written);
    session.problems.extend(parted);
}

/// The refusal of each key of `written` that a linked copy now holds
/// otherwise. Each copy's own reference decides whether it is rewritten, and
/// TrenchBroom's next sync would give every copy one copy's value.
fn parted(session: &Session<'_>, written: &[(NodeId, &str)]) -> Vec<String> {
    let document = &session.opening.input.maps[0].document;
    let links = &session.links;
    let mut problems = Vec::new();
    let mut seen = HashSet::new();
    for &(id, key) in written {
        let source = document.entity_position(id);
        let place = source.and_then(|source| Some((source, links.place(source)?)));
        let Some((source, place)) = place.filter(|(_, place)| place.position > 0) else {
            continue;
        };
        let Place { link, position, .. } = place;
        if !seen.insert((link, position, key)) {
            continue;
        }
        let copies = match links.counterparts(document, place) {
            Ok(copies) => copies,
            Err(reason) => {
                if !problems.contains(&reason) {
                    problems.push(reason);
                }
                continue;
            }
        };
        let members = std::iter::once(source).chain(copies.iter().map(|copy| copy.entity));
        let protected = protected_keys(members.map(|member| &document.entities[member]));
        if protected.iter().any(|held| held == key) {
            continue;
        }
        let held = |entity: usize| {
            let entity = session.run.entity(document.entities[entity].id);
            entity.and_then(|entity| entity.property(key))
        };
        let apart: Vec<usize> = copies
            .iter()
            .filter(|copy| held(copy.entity) != held(source))
            .map(|copy| copy.instance)
            .collect();
        if apart.is_empty() {
            continue;
        }
        let object = session.object_of(source).expect("an entity");
        let blocked = Blocked::RewritesOneCopy {
            object: session.describe(object),
            key: key.to_string(),
            link: links.links[link].id.clone(),
            copy: links.to_part(link, place.instance, &apart),
        };
        problems.push(blocked.to_string());
    }
    problems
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
