// Reads every declared glow off a QuickJS descriptor.
// See: context/lib/scripting.md §1 (parser twins)

use super::super::*;
use super::strict_block::own_field_from_js;

/// The `glow` of the table at `parent_path`, where no weapon state may drive it.
pub(super) fn glow_from_js(
    parent: &Object<'_>,
    parent_path: &str,
) -> Result<Option<GlowDescriptor>, DescriptorError> {
    let value = own_field_from_js(parent, GLOW_KEY, GLOW_DEPTH, || inherited_glow(parent_path))?;
    glow_from_value(value, &format!("{parent_path}.{GLOW_KEY}"))
}

/// Read raw, ahead of the JSON bridge, which rewrites what the strict checks
/// judge.
pub(super) fn weapon_glows_from_js(weapon: &Object<'_>) -> Result<WeaponGlows, DescriptorError> {
    const WEAPON: &str = "components.weapon";
    let value = own_field_from_js(weapon, GLOW_KEY, WEAPON_GLOW_DEPTH, || {
        inherited_glow(WEAPON)
    })?;
    let mut glows = WeaponGlows {
        weapon: weapon_glow_from_value(value, &format!("{WEAPON}.{GLOW_KEY}"))?,
        projectile: projectile_glow_from_js(weapon, WEAPON)?,
        modes: Vec::new(),
    };
    let modes: JsValue = weapon.get("modes").map_err(js_err)?;
    if let Some(modes) = modes.as_array() {
        for index in 0..modes.len() {
            let mode: JsValue = modes.get(index).map_err(js_err)?;
            glows.modes.push(match mode.as_object() {
                Some(mode) => projectile_glow_from_js(mode, &format!("{WEAPON}.modes[{index}]"))?,
                None => ProjectileGlow::default(),
            });
        }
    }
    Ok(glows)
}

/// `owner` is a weapon or a mode handle. A misshapen table on the way down is
/// left to the descriptor's own reader, which names it.
fn projectile_glow_from_js(
    owner: &Object<'_>,
    owner_path: &str,
) -> Result<ProjectileGlow, DescriptorError> {
    let mut declared = ProjectileGlow::default();
    let Some(visual) = object_js(owner, "projectile")?
        .map(|projectile| object_js(&projectile, "visual"))
        .transpose()?
        .flatten()
    else {
        return Ok(declared);
    };
    let path = format!("{owner_path}.projectile.visual");
    if let Some(body) = object_js(&visual, "body")? {
        declared.glow = glow_from_js(&body, &format!("{path}.body"))?;
    }
    if let Some(light) = object_js(&visual, "light")? {
        let path = format!("{path}.light");
        let value = own_field_from_js(&light, FOLLOW_GLOW_KEY, 0, || inherited_follow_glow(&path))?;
        declared.follow_glow = follow_glow_from_value(value, &path)?;
    }
    Ok(declared)
}

fn object_js<'js>(parent: &Object<'js>, key: &str) -> Result<Option<Object<'js>>, DescriptorError> {
    let raw: JsValue = parent.get(key).map_err(js_err)?;
    Ok(raw.as_object().cloned())
}
