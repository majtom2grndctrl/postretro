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

/// The engine classes' keys that name objects of the same map. The engine FGD
/// types them all `string`, as it does a script reaction's name or a map
/// catalog id, so its types cannot tell them apart.
const REFERENCES: &[(&str, &str)] = &[
    ("light_dynamic", "carrier"),
    ("light_dynamic_spot", "carrier"),
    ("kinematic_mover", "path"),
    ("kinematic_waypoint", "next"),
    ("trigger_volume", "target_tag"),
    ("switch", "target_tag"),
    ("trigger_teleport", "target"),
    ("trigger_teleport", "landmark"),
    ("level_seam", "landmark"),
    ("ghost_link", "landmark"),
    ("ghost_link", "target"),
    ("ghost_link", "ghost_tags"),
    ("ai_attack_pool", "member_tag"),
];

/// Keys that hold several names, separated by spaces.
const LISTS: &[&str] = &["ghost_tags"];

/// The command whose `command_arg` names a waypoint, in each spelling the
/// compiler reads.
const GO_TO_NODE: [&str; 3] = ["go_to_path_node", "goToPathNode", "3"];

pub(super) fn dangling(view: &View<'_>, definitions: &Definitions, findings: &mut Findings) {
    let carried = carried(view, definitions);
    for at in 0..view.entities.len() {
        let entity = view.entity(at);
        for (key, value) in &entity.properties {
            if !names_objects(entity, key, definitions) {
                continue;
            }
            let value = value.trim();
            let names: Vec<&str> = if LISTS.contains(&key.as_str()) {
                value.split_whitespace().collect()
            } else {
                vec![value]
            };
            for missing in names {
                if missing.is_empty() || carried.contains(missing) {
                    continue;
                }
                let close = close_matches(missing, carried.iter().copied());
                let mend = did_you_mean(&close).unwrap_or_else(|| {
                    "name the object it should reach, or correct this".to_string()
                });
                findings.add_fault(
                    Rule::DanglingReference,
                    Some(ObjectId::Entity(at)),
                    format!(
                        "`{key}` names `{missing}`, which nothing in the map has as its `name` \
                         or in its `_tags`; {mend}"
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

/// Whether `key` on `entity` names objects of the map: an engine key that
/// does, or one a definition types as naming a target.
fn names_objects(entity: &Entity, key: &str, definitions: &Definitions) -> bool {
    if !is_reference(entity, key) {
        return false;
    }
    let class = entity.classname();
    if REFERENCES.contains(&(class, key)) {
        return true;
    }
    if key == "command_arg" {
        return matches!(class, "trigger_volume" | "switch")
            && entity
                .property("command")
                .is_some_and(|command| GO_TO_NODE.contains(&command.trim()));
    }
    let class = definitions.of_entity(entity).found;
    class
        .and_then(|class| class.key(key))
        .is_some_and(|decl| decl.ty == KeyType::TargetDestination)
}

/// Every name something answers to: a `name`, a tag of its own or one a
/// spawner gives, or the value of a key a definition types as a target's.
fn carried<'d>(view: &View<'d>, definitions: &Definitions) -> BTreeSet<&'d str> {
    let mut carried = BTreeSet::new();
    for entity in &view.document.entities {
        carried.extend(name(entity).map(str::trim));
        carried.extend(tags(entity).into_iter().flat_map(str::split_whitespace));
        if let Some(given) = entity.property("spawned_tags") {
            carried.extend(given.split_whitespace());
        }
        let Some(class) = definitions.of_entity(entity).found else {
            continue;
        };
        let sources = class.keys.iter().filter(
            |decl| matches!(&decl.ty, KeyType::Other(word) if word.eq_ignore_ascii_case("target_source")),
        );
        carried.extend(
            sources
                .filter_map(|decl| entity.property(&decl.name))
                .map(str::trim),
        );
    }
    carried
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::fgd::ClassKind;

    #[test]
    fn every_listed_key_is_one_its_class_declares() {
        let engine = Definitions::of(None);
        for (class, key) in REFERENCES {
            let class = engine.class(class, ClassKind::Point);
            let found = class.found.expect("an engine class");
            assert!(found.key(key).is_some(), "{} {key}", class.name);
        }
    }
}
