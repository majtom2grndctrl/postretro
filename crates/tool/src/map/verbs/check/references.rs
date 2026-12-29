//! `check`'s rule on references: a key that names an object by `name` or tag
//! which nothing in the map carries.
//!
//! See: context/lib/build_pipeline.md §Read surface

use std::collections::BTreeSet;

use super::finding::{Fault, Findings, Rule};
use crate::map::fgd::{Definitions, KeyType, did_you_mean};
use crate::map::query::refs::{name, tags};
use crate::map::references::{Reads, reads, tokens};
use crate::map::select::suggest::close_matches;
use crate::map::view::{ObjectId, View};

/// Where a key's names stand on what it reaches.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stands {
    Name,
    Tag,
    /// Which of the two a project's script reads is not known.
    Either,
}

/// What a dangling key of `reads` would have found. `None` for one that may
/// name nothing of the map: a `checkpoint` a script owns, or a key nothing
/// declares.
fn stands(reads: Reads) -> Option<Stands> {
    Some(match reads {
        Reads::Mover
        | Reads::Waypoint
        | Reads::Node
        | Reads::Destination
        | Reads::Landmark
        | Reads::Seam => Stands::Name,
        Reads::Driven | Reads::Ghosted | Reads::Member => Stands::Tag,
        Reads::Typed => Stands::Either,
        Reads::Checkpoint | Reads::Undeclared => return None,
    })
}

pub(super) fn dangling(view: &View<'_>, definitions: &Definitions, findings: &mut Findings) {
    let names = names(view, definitions);
    let tags = given_tags(view);
    for at in 0..view.entities.len() {
        let entity = view.entity(at);
        for (key, value) in &entity.properties {
            let Some(reads) = reads(entity, key, definitions) else {
                continue;
            };
            let Some(stands) = stands(reads) else {
                continue;
            };
            let (sought, where_it_is) = match stands {
                Stands::Name => (vec![&names], "as its `name`"),
                Stands::Tag => (vec![&tags], "in its `_tags`"),
                Stands::Either => (vec![&names, &tags], "as its `name` or in its `_tags`"),
            };
            // A project's key holds one name, whatever it is made of.
            let wanted: Vec<&str> = if reads == Reads::Typed {
                vec![value.trim()]
            } else {
                tokens(value, reads)
            };
            for missing in wanted {
                if missing.is_empty() || sought.iter().any(|held| held.contains(missing)) {
                    continue;
                }
                let mend = match stands {
                    Stands::Tag if names.contains(missing) => {
                        "something has it as its `name`, which this key does not read: add it to \
                         that one's `_tags`"
                            .to_string()
                    }
                    Stands::Name if tags.contains(missing) => {
                        "something has it in its `_tags`, which this key does not read: set its \
                         `name`"
                            .to_string()
                    }
                    _ => {
                        let held = sought.iter().flat_map(|held| held.iter().copied());
                        did_you_mean(&close_matches(missing, held)).unwrap_or_else(|| {
                            "name the object it should reach, or correct this".to_string()
                        })
                    }
                };
                findings.add_fault(
                    Rule::DanglingReference,
                    Some(ObjectId::Entity(at)),
                    format!(
                        "`{key}` names `{missing}`, which nothing in the map has {where_it_is}; \
                         {mend}"
                    ),
                    Fault::Reference {
                        key: key.clone(),
                        name: missing.to_string(),
                    },
                );
            }
        }
    }
}

/// Each `name`, and each value of a key a definition types as a target's.
fn names<'d>(view: &View<'d>, definitions: &Definitions) -> BTreeSet<&'d str> {
    let mut names = BTreeSet::new();
    for entity in &view.document.entities {
        names.extend(name(entity).map(str::trim));
        let Some(class) = definitions.of_entity(entity).found else {
            continue;
        };
        let targets = class.keys.iter().filter(|decl| {
            matches!(&decl.ty, KeyType::Other(word) if word.eq_ignore_ascii_case("target_source"))
        });
        let targets = targets.filter_map(|decl| entity.property(&decl.name));
        names.extend(targets.map(str::trim));
    }
    names
}

/// Each tag an entity has, or that a spawner gives what it spawns.
fn given_tags<'d>(view: &View<'d>) -> BTreeSet<&'d str> {
    let mut given = BTreeSet::new();
    for entity in &view.document.entities {
        given.extend(tags(entity).into_iter().flat_map(str::split_whitespace));
        let spawned = entity.property("spawned_tags").unwrap_or_default();
        given.extend(spawned.split_whitespace());
    }
    given
}
