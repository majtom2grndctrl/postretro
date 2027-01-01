//! `check`'s rules on classes, keys and values: what the FGDs declare, the
//! keys the engine needs and nothing else asks for, and the fog cap.
//!
//! See: context/lib/build_pipeline.md §Read surface

use postretro_level_compiler::format::quake_map::light::is_light_classname;
use postretro_level_format::fog_volumes::MAX_FOG_VOLUMES;

use super::finding::{Fault, Findings, Rule};
use crate::map::document::Entity;
use crate::map::edit::facing::is_facing_key;
use crate::map::fgd::{
    ClassKind, ClassUse, Definitions, KeyDecl, KeyType, ValueCheck, check_value, did_you_mean,
};
use crate::map::query::stats::fog_volumes;
use crate::map::view::{ObjectId, View};

/// Keys the engine needs that the compiler lets pass and no FGD marks: class,
/// key, and what becomes of an entity without a value.
const NEEDED: &[(&str, &str, &str)] = &[
    (
        "entity_spawner",
        "archetype",
        "it spawns nothing; set it to an enemy archetype's name",
    ),
    (
        "entity_spawner",
        "count",
        "it spawns nothing; set it to how many it spawns each time it fires, or to 0 to turn it \
         off on purpose",
    ),
    (
        "prop_mesh",
        "model",
        "it draws nothing; set it to a model's path from the content root",
    ),
    (
        "projectile_trap",
        "weapon",
        "it never fires; set it to a projectile weapon's name",
    ),
    (
        "item_spawn",
        "item",
        "it yields nothing; set it to a touchable item descriptor's name",
    ),
];

/// Whether `key` needs no declaration on the class: the `classname`, a place,
/// and TrenchBroom's own keys, or another way to write a facing where the
/// class has one, which the engine reads alike.
fn goes_undeclared(class_use: &ClassUse<'_>, key: &str) -> bool {
    match key {
        "classname" | "origin" => true,
        "wad" | "mapversion" => class_use.name == "worldspawn",
        _ if key.starts_with("_tb_") => true,
        _ if is_facing_key(key) => class_use.found.is_some_and(|class| {
            let faces = class.keys.iter().any(|decl| is_facing_key(&decl.name));
            // A turn writes an `angle` on every other point entity.
            let turned = key == "angle"
                && class.kind == ClassKind::Point
                && !is_light_classname(class_use.name);
            faces || turned
        }),
        _ => false,
    }
}

/// Classes and keys against the FGDs, and each value against its key's type.
pub(super) fn definitions(view: &View<'_>, definitions: &Definitions, findings: &mut Findings) {
    let worldspawn = view
        .worldspawn
        .map(|source| (ObjectId::Worldspawn, source))
        .into_iter();
    let entities = view.entities.iter().enumerate();
    let entities = entities.map(|(at, entity)| (ObjectId::Entity(at), entity.source));
    for (object, source) in worldspawn.chain(entities) {
        let entity = &view.document.entities[source];
        let class_use = definitions.of_entity(entity);
        let Some(class) = class_use.found else {
            let mut message = class_use.undeclared_since();
            if !entity.brushes.is_empty() {
                message.push_str(", and the build drops the brushes of a class it does not know");
            }
            match did_you_mean(&definitions.close_classes(class_use.name)) {
                Some(meant) => message.push_str(&format!("; {meant}")),
                None => message.push_str(
                    "; if the game's scripts define it, declare it in an FGD the project lists \
                     under `[trenchbroom] definitions`",
                ),
            }
            findings.add(Rule::UnknownClass, object, message);
            continue;
        };
        for (key, value) in &entity.properties {
            let Some(decl) = class.key(key) else {
                if goes_undeclared(&class_use, key) {
                    continue;
                }
                let mut message = format!(
                    "`{}` declares no key `{key}`{}",
                    class_use.name,
                    class_use.unread()
                );
                match did_you_mean(&class.close_keys(key)) {
                    Some(meant) => message.push_str(&format!("; {meant}")),
                    None => message.push_str("; `unset` it, unless a script reads it"),
                }
                let fault = Fault::Key {
                    entity: source,
                    key: key.clone(),
                };
                findings.add_fault(Rule::UnknownKey, Some(object), message, fault);
                continue;
            };
            // The compiler reads a blank value as an absent key.
            if value.trim().is_empty() {
                continue;
            }
            if let Some(reason) = unread(class_use.name, decl, value) {
                findings.add_fault(
                    Rule::Value,
                    Some(object),
                    format!("`{key}` is \"{value}\": {reason}"),
                    Fault::Value {
                        entity: source,
                        key: key.clone(),
                        value: value.clone(),
                    },
                );
            }
        }
    }
}

/// Why neither the build nor the engine reads `value`, `None` where one does.
fn unread(class: &str, decl: &KeyDecl, value: &str) -> Option<String> {
    let negative = value.parse::<i32>().is_ok_and(|number| number < 0);
    if class == "entity_spawner" && decl.name == "count" && negative {
        let reason = "it spawns nothing below 1; set it to how many it spawns each time it \
                      fires, or to 0 to turn it off on purpose";
        return Some(reason.to_string());
    }
    match check_value(decl, value) {
        ValueCheck::Refuse(reason) if !reads(class, decl, value) => Some(reason),
        _ => None,
    }
}

/// Whether the build reads a value no edit would write. An edit takes one
/// plain form; a map may hold another that works, and that is no fault.
fn reads(class: &str, decl: &KeyDecl, value: &str) -> bool {
    match decl.ty {
        KeyType::Integer => {
            // The engine reads a spawner's `count` with its spaces.
            let number = if class == "entity_spawner" {
                value
            } else {
                value.trim()
            };
            // A light's whole numbers may be written as decimals.
            let is_light = is_light_classname(class) || class == "light_area";
            number.parse::<i32>().is_ok()
                || is_light
                    && number
                        .parse::<f32>()
                        .is_ok_and(|number| number.is_finite() && number.fract() == 0.0)
        }
        KeyType::Color255 => {
            let channels: Vec<_> = value.split_whitespace().map(str::parse::<u8>).collect();
            channels.len() == 3 && channels.iter().all(Result::is_ok)
        }
        _ => false,
    }
}

pub(super) fn needed_keys(view: &View<'_>, findings: &mut Findings) {
    for at in 0..view.entities.len() {
        let entity = view.entity(at);
        for (class, key, without) in NEEDED {
            if entity.classname() == *class
                && let Some(state) = unset(entity, key)
            {
                let message = format!("`{key}` is {state}, so {without}");
                findings.add(Rule::NeededKey, ObjectId::Entity(at), message);
            }
        }
        // Absent, it reads as the default player.
        if entity.classname() == "player_spawn" && unset(entity, "entity_class") == Some("blank") {
            findings.add(
                Rule::NeededKey,
                ObjectId::Entity(at),
                "`entity_class` is blank, so no player starts here; set it to the player's class, \
                 or `unset` it for the default, `player`",
            );
        }
    }
}

/// Whether `key` gives the engine no value, and how. Spaces alone name
/// nothing either.
fn unset(entity: &Entity, key: &str) -> Option<&'static str> {
    match entity.property(key) {
        None => Some("absent"),
        Some(value) if value.trim().is_empty() => Some("blank"),
        Some(_) => None,
    }
}

pub(super) fn fog_cap(view: &View<'_>, findings: &mut Findings) {
    let fog = fog_volumes(view);
    for &entity in fog.iter().skip(MAX_FOG_VOLUMES) {
        findings.add_fault(
            Rule::FogCap,
            Some(ObjectId::Entity(entity)),
            format!(
                "the map has {} fog volumes, lamps and tubes, and the engine takes the first \
                 {MAX_FOG_VOLUMES} in the file; the build drops the rest, so remove or join some",
                fog.len()
            ),
            Fault::FogCap,
        );
    }
}
