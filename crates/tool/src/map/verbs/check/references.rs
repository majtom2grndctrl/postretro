//! `check`'s rule on references: a key that names an object by `name` or tag
//! which nothing in the map carries.
//!
//! See: context/lib/build_pipeline.md §Read surface

use std::collections::BTreeSet;

use super::finding::{Fault, Findings, Rule};
use crate::map::document::Entity;
use crate::map::fgd::{Definitions, KeyType, did_you_mean};
use crate::map::query::refs::{is_reference, name, tags};
use crate::map::select::suggest::close_matches;
use crate::map::view::{ObjectId, View};

/// What an engine key reads on the objects it reaches.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reads {
    Name,
    Tag,
}

/// The engine classes' keys that name objects of the same map, and what each
/// reads there. The engine FGD types them all `string`, as it does a script
/// reaction's name or a map catalog id, so its types cannot tell them apart.
const REFERENCES: &[(&str, &str, Reads)] = &[
    ("light_dynamic", "carrier", Reads::Name),
    ("light_dynamic_spot", "carrier", Reads::Name),
    ("kinematic_mover", "path", Reads::Name),
    ("kinematic_waypoint", "next", Reads::Name),
    ("trigger_volume", "target_tag", Reads::Tag),
    ("switch", "target_tag", Reads::Tag),
    ("trigger_teleport", "target", Reads::Name),
    ("trigger_teleport", "landmark", Reads::Name),
    ("level_seam", "landmark", Reads::Name),
    ("level_seam_prefetch", "seam", Reads::Name),
    ("ghost_link", "landmark", Reads::Name),
    ("ghost_link", "target", Reads::Name),
    ("ghost_link", "ghost_tags", Reads::Tag),
    ("ai_attack_pool", "member_tag", Reads::Tag),
];

/// Keys that hold several names, separated by spaces.
const LISTS: &[&str] = &["ghost_tags"];

/// The command whose `command_arg` names a waypoint, in each spelling the
/// compiler reads.
const GO_TO_NODE: [&str; 3] = ["go_to_path_node", "goToPathNode", "3"];

pub(super) fn dangling(view: &View<'_>, definitions: &Definitions, findings: &mut Findings) {
    let names = names(view, definitions);
    let tags = given_tags(view);
    for at in 0..view.entities.len() {
        let entity = view.entity(at);
        for (key, value) in &entity.properties {
            let Some(reads) = names_objects(entity, key, definitions) else {
                continue;
            };
            // Which of the two a project's script reads is not known.
            let (sought, where_it_is) = match reads {
                Some(Reads::Name) => (vec![&names], "as its `name`"),
                Some(Reads::Tag) => (vec![&tags], "in its `_tags`"),
                None => (vec![&names, &tags], "as its `name` or in its `_tags`"),
            };
            let value = value.trim();
            let wanted: Vec<&str> = if LISTS.contains(&key.as_str()) {
                value.split_whitespace().collect()
            } else {
                vec![value]
            };
            for missing in wanted {
                if missing.is_empty() || sought.iter().any(|held| held.contains(missing)) {
                    continue;
                }
                let mend = match reads {
                    Some(Reads::Tag) if names.contains(missing) => {
                        "something has it as its `name`, which this key does not read: add it to \
                         that one's `_tags`"
                            .to_string()
                    }
                    Some(Reads::Name) if tags.contains(missing) => {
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

/// Whether `key` on `entity` names objects of the map, an engine key that
/// does or one a definition types as naming a target, and what it reads
/// there where that is known.
fn names_objects(entity: &Entity, key: &str, definitions: &Definitions) -> Option<Option<Reads>> {
    if !is_reference(entity, key) {
        return None;
    }
    let class = entity.classname();
    let mut listed = REFERENCES.iter();
    if let Some((.., reads)) = listed.find(|(of, named, _)| (*of, *named) == (class, key)) {
        return Some(Some(*reads));
    }
    if key == "command_arg" {
        let goes = matches!(class, "trigger_volume" | "switch")
            && entity
                .property("command")
                .is_some_and(|command| GO_TO_NODE.contains(&command.trim()));
        return goes.then_some(Some(Reads::Name));
    }
    let class = definitions.of_entity(entity).found?;
    (class.key(key)?.ty == KeyType::TargetDestination).then_some(None)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::fgd::ClassKind;

    #[test]
    fn every_listed_key_is_one_its_class_declares() {
        let engine = Definitions::of(None);
        for (class, key, _) in REFERENCES {
            let class = engine.class(class, ClassKind::Point);
            let found = class.found.expect("an engine class");
            assert!(found.key(key).is_some(), "{} {key}", class.name);
        }
    }
}
