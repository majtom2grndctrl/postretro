//! `check`'s rules on groups and layers: what TrenchBroom drops from them or
//! the compiler cannot tell apart, and linked copies that no longer match.
//!
//! See: context/lib/build_pipeline.md §Read surface

use std::rc::Rc;

use super::finding::{Fault, Findings, Rule};
use crate::map::fgd::{ClassKind, Definitions};
use crate::map::index::descriptor::shell_word;
use crate::map::verbs::edit::Links;
use crate::map::view::containers::{ContainerKind, DropReason, Warning, container_kind};
use crate::map::view::{ObjectId, View};

/// Every key TrenchBroom keeps on a group when it saves.
const GROUP_KEYS: [&str; 8] = [
    "classname",
    "_tb_type",
    "_tb_name",
    "_tb_id",
    "_tb_linked_group_id",
    "_tb_transformation",
    "_tb_group",
    "_tb_layer",
];

/// Every key TrenchBroom keeps on a layer when it saves.
const LAYER_KEYS: [&str; 8] = [
    "classname",
    "_tb_type",
    "_tb_name",
    "_tb_id",
    "_tb_layer_sort_index",
    "_tb_layer_locked",
    "_tb_layer_hidden",
    "_tb_layer_omit_from_export",
];

/// Ids the compiler reads as shared, containers TrenchBroom drops, and the
/// keys it drops from one it keeps.
pub(super) fn containers(view: &View<'_>, definitions: &Definitions, findings: &mut Findings) {
    let object = |entity: usize| view.object_at(view.document.entities[entity].id);
    let shared: Vec<usize> = view
        .warnings
        .iter()
        .filter_map(|warning| match warning {
            Warning::SharedId { entities, .. } => Some(entities),
            Warning::Dropped { .. } => None,
        })
        .flatten()
        .copied()
        .collect();
    for warning in &view.warnings {
        match warning {
            Warning::SharedId { id, entities } => {
                let names: Vec<String> = entities
                    .iter()
                    .map(|&entity| {
                        let name = view.document.entities[entity].property("_tb_name");
                        format!("\"{}\"", name.unwrap_or_default())
                    })
                    .collect();
                findings.push(
                    Rule::SharedId,
                    entities.iter().filter_map(|&held| object(held)).collect(),
                    1,
                    format!(
                        "{warning}: {}. Merging two branches as text does this, and mixes what \
                         the two hold: run `postretro map merge <base> <ours> <theirs> -o <out>` \
                         over the three versions from before that merge, then make again in \
                         <out> what was changed since, which `postretro map diff <that merge> \
                         <this map>` lists. Otherwise give each a `_tb_id` of its own, in the \
                         map's text",
                        names.join(", ")
                    ),
                    Some(Fault::SharedId(id.clone())),
                );
            }
            Warning::Dropped {
                reason: DropReason::DuplicateId(_),
                entity,
                ..
            } if shared.contains(entity) => {}
            Warning::Dropped { reason, .. } => {
                let mend = match reason {
                    DropReason::BlankName => "give it a `_tb_name`",
                    DropReason::BadId | DropReason::DuplicateId(_) => {
                        "give it a `_tb_id` nothing else has, a whole number above 0"
                    }
                };
                let message = format!("{warning}; {mend}, in the map's text");
                findings.push(
                    Rule::DroppedContainer,
                    Vec::new(),
                    1,
                    message,
                    (*reason == DropReason::BadId).then_some(Fault::BadContainerId),
                );
            }
        }
    }
    for (source, entity) in view.document.entities.iter().enumerate() {
        let (kept, noun) = match container_kind(entity) {
            Some(ContainerKind::Group) => (&GROUP_KEYS, "group"),
            Some(ContainerKind::Layer) => (&LAYER_KEYS, "layer"),
            None => continue,
        };
        // One dropped whole says so itself.
        let Some(object) = object(source) else {
            continue;
        };
        for (key, value) in &entity.properties {
            if kept.contains(&key.as_str()) {
                continue;
            }
            // The same class, made of brushes, keeps it.
            let brushwork = definitions.class("func_group", ClassKind::Solid).found;
            let kept_there = !entity.brushes.is_empty()
                && brushwork.is_some_and(|class| class.key(key).is_some());
            let mend = if key == "label" {
                format!("the {noun}'s own name finds it: `{noun}:<name>`")
            } else if kept_there {
                let pair = format!("{key}={value}");
                format!(
                    "`add <map> func_group <the brushes inside> {} --into <this {noun}>` makes an \
                     entity of them that keeps it",
                    shell_word(&pair)
                )
            } else {
                "put it on the entities inside that take it, if any do".to_string()
            };
            findings.add_fault(
                Rule::DroppedKey,
                Some(object),
                format!(
                    "TrenchBroom keeps no `{key}` on a {noun} and drops it on its next save; \
                     {mend}. Then take it off the {noun}, in the map's text"
                ),
                Fault::Key {
                    entity: source,
                    key: key.clone(),
                },
            );
        }
    }
}

pub(super) fn linked_copies(
    view: &View<'_>,
    definitions: &Rc<Definitions>,
    findings: &mut Findings,
) {
    let links = Links::of(view, definitions, |_| String::new());
    for odd in links.odd_copies(view.document) {
        let link = odd.link;
        let (rule, message) = if odd.scaled {
            (
                Rule::ScaledCopy,
                format!(
                    "this linked copy is scaled or sheared against the others on `link:{link}`. \
                     TrenchBroom carries edits to it, but the edit verbs refuse inside any copy \
                     on the link; `unlink` this one to edit the rest here"
                ),
            )
        } else {
            (
                Rule::ChangedCopy,
                format!(
                    "this linked copy no longer matches the others on `link:{link}`. The edit \
                     verbs refuse inside any copy on the link, and the next edit TrenchBroom \
                     makes in one overwrites what differs; `unlink` this one to keep it as it is"
                ),
            )
        };
        findings.add(rule, ObjectId::Group(odd.group), message);
    }
}
