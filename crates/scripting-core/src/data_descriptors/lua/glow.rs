// Reads every declared glow off a Luau descriptor, the twin of the JS reader.
// See: context/lib/scripting.md §1 (parser twins)

use super::super::*;
use super::strict_block::own_field_from_lua;

/// The `glow` of the table at `parent_path`, where no weapon state may drive it.
pub(super) fn glow_from_lua(
    parent: &Table,
    parent_path: &str,
) -> Result<Option<GlowDescriptor>, DescriptorError> {
    let value = own_field_from_lua(parent, GLOW_KEY, GLOW_DEPTH, || inherited_glow(parent_path))?;
    glow_from_value(value, &format!("{parent_path}.{GLOW_KEY}"))
}

/// Read raw, ahead of the JSON bridge, which rewrites what the strict checks
/// judge.
pub(super) fn weapon_glows_from_lua(weapon: &Table) -> Result<WeaponGlows, DescriptorError> {
    const WEAPON: &str = "components.weapon";
    let value = own_field_from_lua(weapon, GLOW_KEY, WEAPON_GLOW_DEPTH, || {
        inherited_glow(WEAPON)
    })?;
    let mut glows = WeaponGlows {
        weapon: weapon_glow_from_value(value, &format!("{WEAPON}.{GLOW_KEY}"))?,
        projectile: projectile_glow_from_lua(weapon, WEAPON)?,
        modes: Vec::new(),
    };
    if let Some(modes) = table_lua(weapon, "modes")? {
        for index in 0..modes.raw_len() {
            glows
                .modes
                .push(match modes.get::<LuaValue>(index + 1).map_err(lua_err)? {
                    LuaValue::Table(mode) => {
                        projectile_glow_from_lua(&mode, &format!("{WEAPON}.modes[{index}]"))?
                    }
                    _ => ProjectileGlow::default(),
                });
        }
    }
    Ok(glows)
}

/// `owner` is a weapon or a mode handle. A misshapen table on the way down is
/// left to the descriptor's own reader, which names it.
fn projectile_glow_from_lua(
    owner: &Table,
    owner_path: &str,
) -> Result<ProjectileGlow, DescriptorError> {
    let mut declared = ProjectileGlow::default();
    let Some(visual) = table_lua(owner, "projectile")?
        .map(|projectile| table_lua(&projectile, "visual"))
        .transpose()?
        .flatten()
    else {
        return Ok(declared);
    };
    let path = format!("{owner_path}.projectile.visual");
    if let Some(body) = table_lua(&visual, "body")? {
        declared.glow = glow_from_lua(&body, &format!("{path}.body"))?;
    }
    if let Some(light) = table_lua(&visual, "light")? {
        let path = format!("{path}.light");
        let value =
            own_field_from_lua(&light, FOLLOW_GLOW_KEY, 0, || inherited_follow_glow(&path))?;
        declared.follow_glow = follow_glow_from_value(value, &path)?;
    }
    Ok(declared)
}

fn table_lua(parent: &Table, key: &str) -> Result<Option<Table>, DescriptorError> {
    Ok(match parent.get::<LuaValue>(key).map_err(lua_err)? {
        LuaValue::Table(table) => Some(table),
        _ => None,
    })
}
