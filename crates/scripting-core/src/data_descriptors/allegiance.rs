// Allegiance manifest drains: friendly-fire rows and the player-descriptor faction refusal.
// See: context/lib/entity_model.md §Components · context/lib/scripting.md §2

use super::*;
use crate::data_registry::{
    FactionRegistry, FriendlyFireDefaultsDescriptor, FriendlyFireDescriptor, FriendlyFireDispatch,
    FriendlyFireRowDescriptor, FriendlyFireShots, PLAYER_FACTION_NAME,
};
use postretro_foundation::defense::{DefenseVocabulary, HandleRef};
use serde_json::{Map, Value};

const KEYS: [&str; 2] = ["friendlyFire", "friendlyFireDefaults"];
const ROW_KEYS: [&str; 4] = ["damage", "knockback", "dispatch", "shots"];
const PAIR_KEYS: [&str; 2] = ["fromFaction", "toFaction"];
const DEFAULT_ROW_KEYS: [&str; 2] = ["sameFaction", "crossFaction"];

/// Drain `friendlyFire` and `friendlyFireDefaults` into `factions`. Strict,
/// like sentiment: a malformed row rejects the manifest, naming the row. Both
/// runtimes convert the values to JSON and read them through one parser, so
/// they judge every row alike.
pub fn drain_friendly_fire_js<'js>(
    ctx: &Ctx<'js>,
    obj: &Object<'js>,
    factions: FactionRegistry,
    defense: &DefenseVocabulary,
    scope: &str,
) -> Result<FactionRegistry, DescriptorError> {
    let mut values: [Option<Value>; 2] = [None, None];
    for (slot, key) in values.iter_mut().zip(KEYS) {
        if !obj.contains_key(key).map_err(js_err)? {
            continue;
        }
        let raw: JsValue = obj.get(key).map_err(js_err)?;
        if raw.is_null() || raw.is_undefined() {
            continue;
        }
        *slot = Some(
            conv::js_to_json(ctx, raw)
                .map_err(|error| invalid(scope, format!("`{key}` invalid: {error}")))?,
        );
    }
    apply(values, factions, defense, scope)
}

/// Luau twin of [`drain_friendly_fire_js`].
pub fn drain_friendly_fire_lua(
    table: &Table,
    factions: FactionRegistry,
    defense: &DefenseVocabulary,
    scope: &str,
) -> Result<FactionRegistry, DescriptorError> {
    let mut values: [Option<Value>; 2] = [None, None];
    for (slot, key) in values.iter_mut().zip(KEYS) {
        let raw: LuaValue = table.get(key).map_err(lua_err)?;
        if matches!(raw, LuaValue::Nil) {
            continue;
        }
        *slot = Some(
            conv::lua_to_json(raw)
                .map_err(|error| invalid(scope, format!("`{key}` invalid: {error}")))?,
        );
    }
    apply(values, factions, defense, scope)
}

/// Parse a `setFriendlyFire` step's row: the manifest row's keys beside
/// `pair_keys`, equally strict. `dispatch` types are checked by handle shape
/// only; the frame-end drain resolves their names against the committed
/// vocabulary.
pub fn friendly_fire_row_from_json(
    map: &Map<String, Value>,
    pair_keys: &[&str],
    path: &str,
) -> Result<FriendlyFireRowDescriptor, String> {
    read_row(map, pair_keys, path, None)
}

/// A player pawn always carries [`PLAYER_FACTION_NAME`], so a player
/// descriptor, one with `components.movement` and no `components.behavior`,
/// authors no faction.
pub fn player_descriptor_faction_error(canonical_name: Option<&str>) -> DescriptorError {
    let descriptor = canonical_name.map_or_else(
        || "a player descriptor".to_string(),
        |name| format!("player descriptor `{name}`"),
    );
    DescriptorError::InvalidShape {
        reason: format!(
            "`components.faction` is refused on {descriptor}: every player pawn carries `{PLAYER_FACTION_NAME}`"
        ),
    }
}

fn invalid(scope: &str, reason: String) -> DescriptorError {
    DescriptorError::InvalidShape {
        reason: format!("{scope}: {reason}"),
    }
}

fn apply(
    [rows, defaults]: [Option<Value>; 2],
    factions: FactionRegistry,
    defense: &DefenseVocabulary,
    scope: &str,
) -> Result<FactionRegistry, DescriptorError> {
    let rows = match &rows {
        Some(rows) => pair_rows(rows, defense).map_err(|reason| invalid(scope, reason))?,
        None => Vec::new(),
    };
    let defaults = match &defaults {
        Some(defaults) => {
            default_rows(defaults, defense).map_err(|reason| invalid(scope, reason))?
        }
        None => FriendlyFireDefaultsDescriptor::default(),
    };
    factions
        .with_friendly_fire(rows, &defaults)
        .map_err(|reason| invalid(scope, reason))
}

fn pair_rows(
    value: &Value,
    defense: &DefenseVocabulary,
) -> Result<Vec<FriendlyFireDescriptor>, String> {
    let entries: &[Value] = match value {
        Value::Array(entries) => entries.as_slice(),
        // Luau's empty table converts to an empty object.
        Value::Object(map) if map.is_empty() => &[],
        _ => return Err("`friendlyFire` must be an array".to_string()),
    };
    entries
        .iter()
        .enumerate()
        .map(|(index, entry)| -> Result<FriendlyFireDescriptor, String> {
            let path = format!("`friendlyFire[{index}]`");
            let map = entry
                .as_object()
                .ok_or_else(|| format!("{path} must be an object"))?;
            let from_faction = required_string(map, "fromFaction", &path)?;
            let to_faction = required_string(map, "toFaction", &path)?;
            let row = read_row(
                map,
                &PAIR_KEYS,
                &format!("{path} from `{from_faction}` to `{to_faction}`"),
                Some(defense),
            )?;
            Ok(FriendlyFireDescriptor {
                from_faction,
                to_faction,
                row,
            })
        })
        .collect()
}

fn default_rows(
    value: &Value,
    defense: &DefenseVocabulary,
) -> Result<FriendlyFireDefaultsDescriptor, String> {
    let Value::Object(map) = value else {
        return Err("`friendlyFireDefaults` must be an object".to_string());
    };
    if let Some(key) = map
        .keys()
        .find(|key| !DEFAULT_ROW_KEYS.contains(&key.as_str()))
    {
        return Err(format!("`friendlyFireDefaults`: unknown key `{key}`"));
    }
    let default_row = |key: &str| {
        let path = format!("`friendlyFireDefaults.{key}`");
        match map.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Object(row_map)) => read_row(row_map, &[], &path, Some(defense)).map(Some),
            Some(_) => Err(format!("{path} must be an object")),
        }
    };
    Ok(FriendlyFireDefaultsDescriptor {
        same_faction: default_row("sameFaction")?,
        cross_faction: default_row("crossFaction")?,
    })
}

/// Read one row's keys. Scale ranges are checked where the row resolves
/// (`FriendlyFireRow::from_descriptor`), which names the row too. With a
/// vocabulary, each `dispatch` type must be registered in it.
fn read_row(
    map: &Map<String, Value>,
    pair_keys: &[&str],
    path: &str,
    defense: Option<&DefenseVocabulary>,
) -> Result<FriendlyFireRowDescriptor, String> {
    if let Some(key) = map
        .keys()
        .find(|key| !ROW_KEYS.contains(&key.as_str()) && !pair_keys.contains(&key.as_str()))
    {
        return Err(format!("{path}: unknown key `{key}`"));
    }
    let damage = optional_number(map, "damage", path)?
        .ok_or_else(|| format!("{path}: missing required `damage`"))?;
    let knockback = optional_number(map, "knockback", path)?;
    let dispatch = match map.get("dispatch") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(true)) => Some(FriendlyFireDispatch::All),
        Some(Value::Bool(false)) => Some(FriendlyFireDispatch::None),
        Some(Value::Array(entries)) => Some(FriendlyFireDispatch::Types(
            entries
                .iter()
                .enumerate()
                .map(|(index, entry)| {
                    dispatch_type(entry, &format!("{path}: `dispatch[{index}]`"), defense)
                })
                .collect::<Result<_, _>>()?,
        )),
        // Luau's empty table converts to an empty object.
        Some(Value::Object(entries)) if entries.is_empty() => {
            Some(FriendlyFireDispatch::Types(Vec::new()))
        }
        Some(other) => {
            return Err(format!(
                "{path}: `dispatch` must be true, false or a list of damage types, got {other}"
            ));
        }
    };
    let shots = match map.get("shots") {
        None | Some(Value::Null) => None,
        Some(Value::String(shots)) if shots == "pass" => Some(FriendlyFireShots::Pass),
        Some(Value::String(shots)) if shots == "stop" => Some(FriendlyFireShots::Stop),
        Some(other) => {
            return Err(format!(
                "{path}: `shots` must be \"pass\" or \"stop\", got {other}"
            ));
        }
    };
    Ok(FriendlyFireRowDescriptor {
        damage,
        knockback,
        dispatch,
        shots,
    })
}

fn dispatch_type(
    entry: &Value,
    path: &str,
    defense: Option<&DefenseVocabulary>,
) -> Result<String, String> {
    let handle = HandleRef::from_json(entry).map_err(|error| format!("{path}: {error}"))?;
    let name = handle
        .expect_damage_type()
        .map_err(|error| format!("{path}: {error}"))?;
    if defense.is_some_and(|defense| defense.type_index(name).is_none()) {
        return Err(format!(
            "{path}: damage type `{name}` is not registered in `defineMod({{ damageTypes }})`"
        ));
    }
    Ok(name.to_string())
}

fn required_string(map: &Map<String, Value>, key: &str, path: &str) -> Result<String, String> {
    match map.get(key) {
        Some(Value::String(value)) => Ok(value.clone()),
        None | Some(Value::Null) => Err(format!("{path}: missing required `{key}`")),
        Some(other) => Err(format!("{path}: `{key}` must be a string, got {other}")),
    }
}

fn optional_number(map: &Map<String, Value>, key: &str, path: &str) -> Result<Option<f32>, String> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(value)) => Ok(value.as_f64().map(|value| value as f32)),
        Some(other) => Err(format!("{path}: `{key}` must be a number, got {other}")),
    }
}
