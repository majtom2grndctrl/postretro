// Data-context descriptors: Luau reader for `components.weaponSpeed`. Mirrors
// `js/weapon_speed.rs`.
// See: context/lib/scripting.md §1 (parser twins)

use super::super::*;

pub(super) fn weapon_speed_from_lua(
    raw: LuaValue,
) -> Result<WeaponSpeedDescriptor, DescriptorError> {
    let LuaValue::Table(block) = raw else {
        return Err(weapon_speed_not_an_object());
    };
    let mut keys = Vec::new();
    for pair in block.pairs::<LuaValue, LuaValue>() {
        let (key, _) = pair.map_err(lua_err)?;
        keys.push(match key {
            LuaValue::String(key) => key.to_str().map_err(lua_err)?.to_string(),
            LuaValue::Integer(key) => key.to_string(),
            LuaValue::Number(key) => key.to_string(),
            other => format!("<{}>", other.type_name()),
        });
    }
    weapon_speed_from_entries(keys, |key| {
        Ok(Some(match block.get::<LuaValue>(key).map_err(lua_err)? {
            LuaValue::Nil => return Ok(None),
            LuaValue::Integer(value) => RawSpeedEntry::Number(value as f64),
            LuaValue::Number(value) => RawSpeedEntry::Number(value),
            table @ LuaValue::Table(_) => {
                RawSpeedEntry::Object(conv::lua_to_json(table).map_err(lua_err)?)
            }
            _ => RawSpeedEntry::Other,
        }))
    })
}
