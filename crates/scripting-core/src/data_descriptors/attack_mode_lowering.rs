// Load-time lowering of attack-mode handles: a weapon's `modes`, `defaultMode`
// and alt-fire routes, and an attack's `weapon` and `mode` references. Its
// weapon-identity reader also serves `wield` actions and equipment sets.
// See: context/lib/scripting.md §2 (Attack-mode declarations)

use serde_json::{Map, Value};

use super::DescriptorError;
use super::behavior_lowering::{found, handle_name, kind_of, shape};

/// Path every weapon lowering error names a field under.
const WEAPON: &str = "components.weapon";

/// The fields a `defineAttackMode` declaration may carry besides its `kind`
/// and `name`.
const DECLARATION_FIELDS: &[&str] = &[
    "label",
    "primary",
    "secondary",
    "rangeScale",
    "damageType",
    "projectile",
    "splash",
    "clips",
];

const MODE_KIND: &str = "attackMode";
const ROUTE_KIND: &str = "attackModeRoute";

/// One listed mode handle as authored, for the equal-copies rule.
struct Listed {
    name: String,
    handle: Map<String, Value>,
    path: String,
}

/// Lower an authored `components.weapon` value in place: each `modes` handle
/// becomes its inline declaration with its `name`, `defaultMode` the listed
/// mode's name, and a route in `secondary` (the weapon's or a mode's) becomes
/// `secondaryRoute`. An empty `modes` list installs as no list. Bounds and
/// listing rules stay with the descriptor's own validation.
pub(crate) fn lower_weapon_attack_modes(weapon: &mut Value) -> Result<(), DescriptorError> {
    let Some(root) = weapon.as_object_mut() else {
        // Not an object: serde names the shape error.
        return Ok(());
    };
    reject_authored_route(root, WEAPON)?;

    let listed = listed_modes(root.get("modes"))?;
    if listed.is_empty() {
        root.remove("modes");
    } else {
        let mut lowered = Vec::with_capacity(listed.len());
        for mode in &listed {
            lowered.push(Value::Object(lower_declaration(mode, &listed)?));
        }
        root.insert("modes".to_string(), Value::Array(lowered));
    }

    let default_path = format!("{WEAPON}.defaultMode");
    match root.get("defaultMode") {
        None | Some(Value::Null) => {
            root.remove("defaultMode");
        }
        Some(value) => {
            let name = mode_reference(value, &default_path, &listed)?;
            root.insert("defaultMode".to_string(), Value::String(name));
        }
    }

    lower_secondary(root, &format!("{WEAPON}.secondary"), &listed)
}

/// The authored `modes` list, each entry an attack-mode handle.
fn listed_modes(value: Option<&Value>) -> Result<Vec<Listed>, DescriptorError> {
    let path = format!("{WEAPON}.modes");
    let entries = match value {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(entries)) => entries,
        // An empty Luau table cannot say whether it is a list or a map.
        Some(Value::Object(map)) if map.is_empty() => return Ok(Vec::new()),
        Some(other) => {
            return Err(shape(format!(
                "`{path}` must be a list of attack-mode handles from `defineAttackMode`, found {}",
                kind_of(other)
            )));
        }
    };
    let mut listed = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let entry_path = format!("{path}[{index}]");
        let handle = mode_handle(entry, &entry_path)?;
        if let Some(key) = handle
            .keys()
            .find(|key| !matches!(key.as_str(), "kind" | "name") && !is_declaration_field(key))
        {
            return Err(shape(format!(
                "`{entry_path}.{key}` is not an attack-mode field; `defineAttackMode` declares {}",
                DECLARATION_FIELDS.join(", ")
            )));
        }
        listed.push(Listed {
            name: handle_name(handle),
            handle: handle.clone(),
            path: entry_path,
        });
    }
    Ok(listed)
}

fn is_declaration_field(key: &str) -> bool {
    DECLARATION_FIELDS.contains(&key)
}

/// One listed handle as the inline `AttackModeDescriptor` JSON.
fn lower_declaration(
    mode: &Listed,
    listed: &[Listed],
) -> Result<Map<String, Value>, DescriptorError> {
    let mut declaration = mode.handle.clone();
    declaration.remove("kind");
    // A nil or undefined field reads as omitted.
    declaration.retain(|_, value| !value.is_null());
    lower_secondary(
        &mut declaration,
        &format!("{}.secondary", mode.path),
        listed,
    )?;
    Ok(declaration)
}

/// A route in `secondary` moves to `secondaryRoute`, naming its target mode;
/// an activation stays where it is.
fn lower_secondary(
    fields: &mut Map<String, Value>,
    path: &str,
    listed: &[Listed],
) -> Result<(), DescriptorError> {
    let Some(Value::Object(secondary)) = fields.get("secondary") else {
        return Ok(());
    };
    match secondary.get("kind").and_then(Value::as_str) {
        Some(ROUTE_KIND) => {}
        Some(MODE_KIND) => {
            return Err(shape(format!(
                "`{path}` is an attack-mode handle; alt-fire takes an activation, `attackMode.cycle()` or `attackMode.select(mode)`"
            )));
        }
        _ => return Ok(()),
    }
    let route = match secondary.get("route").and_then(Value::as_str) {
        Some("cycle") => serde_json::json!({ "route": "cycle" }),
        Some("select") => {
            let mode_path = format!("{path}.mode");
            let Some(target) = secondary.get("mode") else {
                return Err(missing_mode(&mode_path));
            };
            let name = mode_reference(target, &mode_path, listed)?;
            serde_json::json!({ "route": "select", "mode": name })
        }
        _ => {
            return Err(shape(format!(
                "`{path}` is an unknown alt-fire route; build one with `attackMode.cycle()` or `attackMode.select(mode)`"
            )));
        }
    };
    fields.remove("secondary");
    fields.insert("secondaryRoute".to_string(), route);
    Ok(())
}

/// `secondaryRoute` is written only by lowering; an author writes the route
/// in `secondary`.
fn reject_authored_route(fields: &Map<String, Value>, path: &str) -> Result<(), DescriptorError> {
    if fields.contains_key("secondaryRoute") {
        return Err(shape(format!(
            "`{path}.secondaryRoute` is written only by load-time lowering; write the route in `{path}.secondary`: `attackMode.cycle()` or `attackMode.select(mode)`"
        )));
    }
    Ok(())
}

/// A reference by identity to one of the weapon's modes, resolved to its
/// name. A handle of a listed name must declare what the listed one does;
/// whether the name is listed at all is the descriptor's own check.
fn mode_reference(value: &Value, path: &str, listed: &[Listed]) -> Result<String, DescriptorError> {
    let handle = mode_handle(value, path)?;
    let name = handle_name(handle);
    if let Some(first) = listed.iter().find(|mode| mode.name == name) {
        same_declaration(handle, path, &first.handle, &first.path)?;
    }
    Ok(name)
}

/// Lower an attack declaration's `weapon` (a weapon's `defineEntity` value) to
/// its canonical name, and its `mode` (a handle the weapon lists) to the
/// mode's name. `path` names the attack handle.
pub(crate) fn lower_attack_weapon_and_mode(
    attack: &Map<String, Value>,
    path: &str,
) -> Result<Map<String, Value>, DescriptorError> {
    let mut lowered = attack.clone();
    let weapon_path = format!("{path}.weapon");
    let weapon = match attack.get("weapon") {
        None | Some(Value::Null) => None,
        Some(Value::Object(entity)) => Some(weapon_entity(entity, &weapon_path)?),
        Some(other) => {
            return Err(shape(format!(
                "`{weapon_path}`: {}; pass the weapon's `defineEntity` value",
                found(other)
            )));
        }
    };
    if let Some((canonical, _)) = &weapon {
        lowered.insert("weapon".to_string(), Value::String(canonical.clone()));
    }
    let mode_path = format!("{path}.mode");
    match attack.get("mode") {
        None | Some(Value::Null) => {
            lowered.remove("mode");
        }
        Some(value) => {
            let handle = mode_handle(value, &mode_path)?;
            let name = handle_name(handle);
            if let Some((canonical, modes)) = &weapon {
                let listed = modes.iter().find_map(|entry| {
                    entry
                        .as_object()
                        .filter(|listed| listed.get("name").and_then(Value::as_str) == Some(&name))
                });
                match listed {
                    Some(listed) => same_declaration(
                        handle,
                        &mode_path,
                        listed,
                        &format!("{canonical}'s components.weapon.modes"),
                    )?,
                    None => {
                        let attack_name = attack
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        return Err(shape(format!(
                            "attack `{attack_name}`: `{mode_path}` names attack mode \"{name}\", which weapon `{canonical}` does not list in `components.weapon.modes`"
                        )));
                    }
                }
            }
            lowered.insert("mode".to_string(), Value::String(name));
        }
    }
    Ok(lowered)
}

/// A weapon's `defineEntity` value: its canonical name and authored modes.
pub(crate) fn weapon_entity<'a>(
    entity: &'a Map<String, Value>,
    path: &str,
) -> Result<(String, &'a [Value]), DescriptorError> {
    if entity.contains_key("kind") {
        return Err(shape(format!(
            "`{path}`: {}; pass the weapon's `defineEntity` value",
            found(&Value::Object(entity.clone()))
        )));
    }
    let Some(Value::Object(weapon)) = entity
        .get("components")
        .and_then(|components| components.get("weapon"))
    else {
        return Err(shape(format!(
            "`{path}` must reference a descriptor with a weapon block: the value `defineEntity` returned for it"
        )));
    };
    let canonical = match entity.get("canonicalName") {
        Some(Value::String(name)) if !name.is_empty() => name.clone(),
        _ => {
            return Err(shape(format!(
                "`{path}` must reference a descriptor with a canonical name"
            )));
        }
    };
    let modes = match weapon.get("modes") {
        Some(Value::Array(modes)) => modes.as_slice(),
        _ => &[],
    };
    Ok((canonical, modes))
}

fn same_declaration(
    handle: &Map<String, Value>,
    path: &str,
    first: &Map<String, Value>,
    first_path: &str,
) -> Result<(), DescriptorError> {
    if comparable(handle) == comparable(first) {
        return Ok(());
    }
    Err(shape(format!(
        "`{path}` declares attack mode \"{}\" differently from `{first_path}`; two attack-mode handles of one name must declare the same mode",
        handle_name(handle)
    )))
}

/// A handle with its nil fields dropped, so an omitted and a nil field agree.
fn comparable(handle: &Map<String, Value>) -> Map<String, Value> {
    let mut fields = handle.clone();
    fields.retain(|_, value| !value.is_null());
    fields
}

/// The attack-mode handle at `path`, or a pathed error naming what stands there.
fn mode_handle<'a>(
    value: &'a Value,
    path: &str,
) -> Result<&'a Map<String, Value>, DescriptorError> {
    if let Value::Object(object) = value
        && object.get("kind").and_then(Value::as_str) == Some(MODE_KIND)
    {
        // The name's own rules are the descriptor's check, at `.name`.
        return match object.get("name") {
            Some(Value::String(_)) => Ok(object),
            _ => Err(shape(format!(
                "`{path}`: the attack-mode handle has no name; give `defineAttackMode` a non-empty string name"
            ))),
        };
    }
    Err(shape(format!(
        "`{path}`: {}; pass the attack-mode handle `defineAttackMode` returned",
        found(value)
    )))
}

fn missing_mode(path: &str) -> DescriptorError {
    shape(format!(
        "`{path}` is missing; `attackMode.select` takes the attack-mode handle `defineAttackMode` returned (in Luau, a misspelled handle reads nil)"
    ))
}
