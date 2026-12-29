//! The keys that refer to other objects of the map, and what each reads on
//! what it reaches.
//!
//! See: context/lib/build_pipeline.md §Map groups

use super::targets::SPAWNER_CLASS;
use crate::map::document::Entity;
use crate::map::fgd::{Definitions, KeyType};
use crate::map::meta::NAME_KEY;
use crate::map::query::refs::{SPAWNED_TAGS_KEY, TAGS_KEY, is_reference, name};

/// How a key finds what it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reads {
    /// The `name` of a mover a light rides.
    Mover,
    /// The `name` of a waypoint.
    Waypoint,
    /// The `name` of a waypoint on the path of a mover the tag reaches.
    Node,
    /// The `name` of a teleport destination.
    Destination,
    /// As [`Reads::Destination`], but never one in another copy of a group
    /// around the reference.
    Landmark,
    /// The `name` of a `level_seam`.
    Seam,
    /// As [`Reads::Seam`], but one no seam has is a script's own.
    Checkpoint,
    /// The `_tags` of what a trigger's command drives.
    Driven,
    /// The `_tags` of a mover.
    Ghosted,
    /// The `_tags` of an enemy, or the `spawned_tags` of its spawner.
    Member,
    /// A `name` or `_tags` anywhere: a key a project's definitions type as
    /// naming a target, whose rule only the project's scripts know.
    Typed,
    /// As [`Reads::Typed`], for a key no definition in force declares: it may
    /// name something, or be plain text.
    Undeclared,
}

impl Reads {
    /// Whether the key names one target, not all that answer.
    pub(crate) fn names_one(self) -> bool {
        matches!(
            self,
            Self::Mover
                | Self::Waypoint
                | Self::Node
                | Self::Destination
                | Self::Landmark
                | Self::Seam
                | Self::Checkpoint
        )
    }

    /// Whether the key names a seam. Seam names are the whole map's, so none
    /// is closer than another.
    pub(crate) fn names_seam(self) -> bool {
        matches!(self, Self::Seam | Self::Checkpoint)
    }

    /// Whether what answers is found by text alone, wherever it stands.
    pub(crate) fn by_text(self) -> bool {
        matches!(self, Self::Typed | Self::Undeclared)
    }

    /// Whether `entity` carries `token` where a key that reads so looks for
    /// it, though a scope or the entity's class may keep the key from it.
    pub(crate) fn answered(self, entity: &Entity, token: &str) -> bool {
        let named = || name(entity).map(str::trim) == Some(token);
        let holds = |key: &str| {
            let held = entity.property(key).unwrap_or_default();
            held.split_whitespace().any(|held| held == token)
        };
        match self {
            Self::Driven | Self::Ghosted => holds(TAGS_KEY),
            Self::Member if entity.classname() == SPAWNER_CLASS => holds(SPAWNED_TAGS_KEY),
            Self::Member => holds(TAGS_KEY),
            Self::Typed | Self::Undeclared => named() || holds(TAGS_KEY),
            _ => named(),
        }
    }
}

/// The engine classes' keys that name objects of the same map. The engine FGD
/// types them all `string`, as it does a script reaction's name or a map
/// catalog id, so its types cannot tell them apart.
const ENGINE: &[(&str, &str, Reads)] = &[
    ("light_dynamic", "carrier", Reads::Mover),
    ("light_dynamic_spot", "carrier", Reads::Mover),
    ("kinematic_mover", "path", Reads::Waypoint),
    ("kinematic_waypoint", "next", Reads::Waypoint),
    ("trigger_volume", "target_tag", Reads::Driven),
    ("switch", "target_tag", Reads::Driven),
    ("trigger_volume", "command_arg", Reads::Node),
    ("switch", "command_arg", Reads::Node),
    ("trigger_teleport", "target", Reads::Destination),
    ("trigger_teleport", "landmark", Reads::Landmark),
    ("level_seam", "landmark", Reads::Landmark),
    ("level_seam_prefetch", "seam", Reads::Seam),
    ("ghost_link", "landmark", Reads::Landmark),
    ("ghost_link", "target", Reads::Destination),
    ("ghost_link", "ghost_tags", Reads::Ghosted),
    ("ai_attack_pool", "member_tag", Reads::Member),
    ("player_spawn", "checkpoint", Reads::Checkpoint),
];

/// The command whose `command_arg` names a waypoint, in each spelling the
/// compiler reads.
const GO_TO_NODE: [&str; 3] = ["go_to_path_node", "goToPathNode", "3"];

/// What `key` on `entity` reads on what it refers to; `None` where it is
/// known to refer to nothing of the map.
pub(crate) fn reads(entity: &Entity, key: &str, definitions: &Definitions) -> Option<Reads> {
    if !is_reference(entity, key) {
        return None;
    }
    if let Some(reads) = engine_reads(entity, key) {
        return reads;
    }
    let class = definitions.of_entity(entity).found;
    match class.and_then(|class| class.key(key)) {
        None => Some(Reads::Undeclared),
        Some(decl) => (decl.ty == KeyType::TargetDestination).then_some(Reads::Typed),
    }
}

/// What the engine reads by `key`; the outer `None` where the key is none of
/// its references.
fn engine_reads(entity: &Entity, key: &str) -> Option<Option<Reads>> {
    let class = entity.classname();
    let mut listed = ENGINE.iter();
    let (.., reads) = listed.find(|(of, named, _)| (*of, *named) == (class, key))?;
    let read = *reads != Reads::Node || {
        let command = entity.property("command").unwrap_or_default();
        GO_TO_NODE.contains(&command.trim())
    };
    Some(read.then_some(*reads))
}

/// The keys of [`ENGINE`] the compiler takes an entity without.
const OPTIONAL: &[(&str, &str)] = &[
    ("light_dynamic", "carrier"),
    ("light_dynamic_spot", "carrier"),
    ("kinematic_waypoint", "next"),
    ("level_seam", "landmark"),
    ("ghost_link", "ghost_tags"),
    ("player_spawn", "checkpoint"),
];

/// Whether the compiler refuses `entity` with no `key`, one that states a
/// name. A tag to drive is what a scope needs.
pub(crate) fn is_needed(entity: &Entity, key: &str) -> bool {
    let of_class = (entity.classname(), key);
    let listed = |&(class, named, reads): &(&str, &str, Reads)| {
        (class, named) == of_class
            && (reads != Reads::Driven || entity.property("target_scope").is_some())
    };
    ENGINE.iter().any(listed) && !OPTIONAL.contains(&of_class)
}

/// The names `value` states to a key that reads `reads`.
pub(crate) fn tokens(value: &str, reads: Reads) -> Vec<&str> {
    if !reads.by_text() && reads != Reads::Ghosted {
        let whole = value.trim();
        return if whole.is_empty() {
            Vec::new()
        } else {
            vec![whole]
        };
    }
    let mut tokens: Vec<&str> = Vec::new();
    // A name can hold a space; `ghost_tags` lists tags alone.
    let whole = std::iter::once(value)
        .filter(|value| reads.by_text() && value.contains(char::is_whitespace));
    for token in value.split_whitespace().chain(whole) {
        if !tokens.contains(&token) {
            tokens.push(token);
        }
    }
    tokens
}

/// One name a key of an entity states.
pub(super) struct Statement<'d> {
    pub(super) key: &'d str,
    pub(super) token: &'d str,
    pub(super) reads: Reads,
}

/// Every name `entity`'s keys state, of those found by text alone the ones
/// `wanted` takes. The class is looked up only for such a one, since most
/// values name nothing.
pub(super) fn statements<'d>(
    entity: &'d Entity,
    definitions: &Definitions,
    wanted: impl Fn(&str) -> bool,
) -> Vec<Statement<'d>> {
    let mut stated = Vec::new();
    for (key, value) in &entity.properties {
        if key == "classname" || key == NAME_KEY || key == TAGS_KEY {
            continue;
        }
        let engine = engine_reads(entity, key);
        if engine == Some(None) {
            continue;
        }
        let reads = engine.flatten();
        let mut tokens = tokens(value, reads.unwrap_or(Reads::Undeclared));
        if reads.is_none() {
            tokens.retain(|token| wanted(token));
        }
        if tokens.is_empty() {
            continue;
        }
        let Some(reads) = reads.or_else(|| self::reads(entity, key, definitions)) else {
            continue;
        };
        let tokens = tokens.into_iter();
        stated.extend(tokens.map(|token| Statement { key, token, reads }));
    }
    stated
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::fgd::ClassKind;

    #[test]
    fn every_listed_key_is_one_its_class_declares() {
        let engine = Definitions::of(None);
        for (class, key, _) in ENGINE {
            let class = engine.class(class, ClassKind::Point);
            let found = class.found.expect("an engine class");
            assert!(found.key(key).is_some(), "{} {key}", class.name);
        }
    }
}
