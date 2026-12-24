// Data-context descriptors: JS reader for `components.weaponSpeed`.
// See: context/lib/scripting.md §1 (parser twins)

use super::super::*;
use rquickjs::object::Filter;

pub(super) fn weapon_speed_from_js<'js>(
    ctx: &Ctx<'js>,
    raw: JsValue<'js>,
) -> Result<WeaponSpeedDescriptor, DescriptorError> {
    // `Object::from_value` accepts arrays and functions, which hold no entries.
    if raw.type_of() != rquickjs::Type::Object {
        return Err(weapon_speed_not_an_object());
    }
    let block = Object::from_value(raw).map_err(|_| weapon_speed_not_an_object())?;
    let keys = block
        .own_keys::<String>(Filter::new().string())
        .map(|key| key.map_err(js_err))
        .collect::<Result<Vec<_>, _>>()?;
    weapon_speed_from_entries(keys, |key| {
        let value: JsValue = block.get(key).map_err(js_err)?;
        if value.is_null() || value.is_undefined() {
            return Ok(None);
        }
        if let Some(number) = value.as_number() {
            return Ok(Some(RawSpeedEntry::Number(number)));
        }
        if value.type_of() != rquickjs::Type::Object {
            return Ok(Some(RawSpeedEntry::Other));
        }
        let json = conv::js_to_json(ctx, value).map_err(js_err)?;
        Ok(Some(RawSpeedEntry::Object(json)))
    })
}
