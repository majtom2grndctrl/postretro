// Weapon-only raw VM guards and descriptor lowering.
use super::super::strict_block::inherited_key;
use super::super::*;
use super::behavior::reject_vm_values_lua;
use super::entity::validate_optional_string_field_lua;
use super::glow::weapon_glows_from_lua;
use super::strict_block::{field_from_lua, own_field_from_lua, raw_value_from_lua};

pub(super) fn weapon_descriptor_from_lua(
    raw: LuaValue,
) -> Result<WeaponDescriptor, DescriptorError> {
    let mut viewmodel_motion = None;
    let mut clips = None;
    let mut glows = WeaponGlows::default();
    if let LuaValue::Table(weapon) = &raw {
        if !weapon
            .raw_get::<LuaValue>("resource")
            .map_err(lua_err)?
            .is_nil()
        {
            return Err(DescriptorError::InvalidShape {
                reason: "`components.weapon.resource` retired; use `components.weapon.ammo` or `components.weapon.heat`".to_string(),
            });
        }
        viewmodel_motion = weapon_motion_from_lua(weapon)?;
        // The bridge carries only own keys, so an inherited `viewmodel` is none.
        let viewmodel: LuaValue = weapon.raw_get("viewmodel").map_err(lua_err)?;
        let has_viewmodel = !viewmodel.is_nil();
        clips = weapon_clips_from_lua(weapon, has_viewmodel)?;
        glows = weapon_glows_from_lua(weapon)?;
        validate_optional_weapon_model_paths_lua(weapon)?;
        validate_optional_weapon_placement_shape_lua(weapon)?;
        validate_optional_projectile_shapes_lua(weapon)?;
        validate_optional_weapon_sound_keys_lua(weapon)?;
        if let Some(knockback) = field_from_lua(weapon, "knockback", KNOCKBACK_BLOCK_DEPTH)? {
            check_knockback(knockback, "components.weapon.knockback")?;
        }
        let melee = matches!(
            weapon.get::<LuaValue>("resolution").map_err(lua_err)?,
            LuaValue::String(resolution) if resolution == "melee"
        );
        let facts = WeaponFacts {
            melee,
            has_viewmodel,
        };
        validate_activation_shapes(weapon, "components.weapon", facts)?;
        validate_mode_shapes(weapon, facts)?;
    }
    let mut json = conv::lua_to_json(raw).map_err(lua_err)?;
    // Already validated from the raw value; the bridge would have dropped or
    // rewritten what the strict checks judge.
    if let Some(weapon) = json.as_object_mut() {
        weapon.remove(WEAPON_MOTION_KEY);
        weapon.remove(WEAPON_CLIPS_KEY);
        weapon.remove(GLOW_KEY);
    }
    let impact = take_weapon_impact(&mut json)?;
    lower_weapon_attack_modes(&mut json)?;
    lower_projectile_trails(&mut json)?;
    lower_quick_melee(&mut json, "components.weapon")?;
    refuse_spread_on_melee(&json)?;
    if let Some(splash) = json.get("splash") {
        validate_optional_knockback_object(splash, "components.weapon.splash.knockback")?;
    }
    let mut descriptor: WeaponDescriptor =
        serde_json::from_value(json).map_err(|e| DescriptorError::InvalidShape {
            reason: format!("`components.weapon` invalid: {e}"),
        })?;
    descriptor.viewmodel_motion = viewmodel_motion;
    descriptor.clips = clips;
    descriptor.impact = impact;
    glows.apply(&mut descriptor)?;
    descriptor.validate()
}

fn weapon_motion_from_lua(
    weapon: &Table,
) -> Result<Option<ViewmodelMotionDescriptor>, DescriptorError> {
    let value = own_field_from_lua(
        weapon,
        WEAPON_MOTION_KEY,
        MOTION_BLOCK_DEPTH,
        inherited_weapon_motion,
    )?;
    viewmodel_motion_from_value(value, WEAPON_MOTION_PATH)
}

fn weapon_clips_from_lua(
    weapon: &Table,
    has_viewmodel: bool,
) -> Result<Option<WeaponClips>, DescriptorError> {
    let value = own_field_from_lua(
        weapon,
        WEAPON_CLIPS_KEY,
        CLIPS_BLOCK_DEPTH,
        inherited_weapon_clips,
    )?;
    weapon_clips_from_value(value, has_viewmodel)
}

/// Reject unsupported VM values before the JSON bridge can treat them as omission.
fn validate_optional_weapon_model_paths_lua(weapon: &Table) -> Result<(), DescriptorError> {
    if !weapon.contains_key("viewmodel").map_err(lua_err)? {
        return Ok(());
    }
    let raw: LuaValue = weapon.get("viewmodel").map_err(lua_err)?;
    if matches!(&raw, LuaValue::Nil | LuaValue::String(_)) {
        return Ok(());
    }
    Err(DescriptorError::InvalidShape {
        reason: format!(
            "`components.weapon.viewmodel` must be a string when supplied, got {}",
            raw.type_name()
        ),
    })
}

/// Preserve malformed sound-key evidence before the JSON bridge coerces it to null.
fn validate_optional_weapon_sound_keys_lua(weapon: &Table) -> Result<(), DescriptorError> {
    let Some(sounds) =
        optional_table_field_lua(weapon, "sounds", "components.weapon.sounds", true)?
    else {
        return Ok(());
    };
    for field in [
        "fire",
        "dryFire",
        "impact",
        "reloadStart",
        "reloadShell",
        "reloadComplete",
        "overheat",
        "modeSelect",
    ] {
        validate_optional_string_field_lua(
            &sounds,
            field,
            &format!("components.weapon.sounds.{field}"),
        )?;
    }
    Ok(())
}

/// Authored placement must not disappear when unsupported VM values become JSON null.
fn validate_optional_weapon_placement_shape_lua(weapon: &Table) -> Result<(), DescriptorError> {
    optional_table_field_lua(weapon, "placement", "components.weapon.placement", true)?;
    Ok(())
}

fn validate_optional_projectile_shapes_lua(weapon: &Table) -> Result<(), DescriptorError> {
    let Some(projectile) =
        optional_table_field_lua(weapon, "projectile", "components.weapon.projectile", false)?
    else {
        return Ok(());
    };
    ghost_flag_lua(&projectile, PROJECTILE_GHOST_PATH)?;
    let Some(visual) = optional_table_field_lua(
        &projectile,
        "visual",
        "components.weapon.projectile.visual",
        false,
    )?
    else {
        return Ok(());
    };
    optional_table_field_lua(
        &visual,
        "trail",
        "components.weapon.projectile.visual.trail",
        true,
    )?;
    Ok(())
}

fn optional_table_field_lua(
    parent: &Table,
    field: &str,
    path: &str,
    reject_malformed: bool,
) -> Result<Option<Table>, DescriptorError> {
    if !parent.contains_key(field).map_err(lua_err)? {
        return Ok(None);
    }
    match parent.get::<LuaValue>(field).map_err(lua_err)? {
        LuaValue::Nil => Ok(None),
        LuaValue::Table(table) => Ok(Some(table)),
        _ if !reject_malformed => Ok(None),
        _ => Err(DescriptorError::InvalidShape {
            reason: format!("`{path}` must be an object when supplied"),
        }),
    }
}

/// Each listed mode handle's lanes and clips get the weapon's raw-value checks;
/// anything else in `modes` is left to lowering, which names it.
fn validate_mode_shapes(weapon: &Table, facts: WeaponFacts) -> Result<(), DescriptorError> {
    let shared = facts.of_a_shared_mode();
    let LuaValue::Table(modes) = weapon.get::<LuaValue>("modes").map_err(lua_err)? else {
        return Ok(());
    };
    for index in 1..=modes.raw_len() {
        if let LuaValue::Table(mode) = modes.get::<LuaValue>(index).map_err(lua_err)? {
            let path = format!("components.weapon.modes[{}]", index - 1);
            reject_vm_values_lua(&mode, &path)?;
            validate_activation_shapes(&mode, &path, shared)?;
            let inherited = || inherited_key(&path, WEAPON_CLIPS_KEY);
            let clips = own_field_from_lua(&mode, WEAPON_CLIPS_KEY, CLIPS_BLOCK_DEPTH, inherited)?;
            check_mode_clips(clips, &path)?;
        }
    }
    Ok(())
}

/// `parent` is a weapon or a mode handle; `prefix` names it.
fn validate_activation_shapes(
    parent: &Table,
    prefix: &str,
    facts: WeaponFacts,
) -> Result<(), DescriptorError> {
    for lane in ["primary", "secondary"] {
        let path = format!("{prefix}.{lane}");
        let Some(action) = optional_table_field_lua(parent, lane, &path, true)? else {
            continue;
        };
        // An alt-fire route (or a misplaced handle) is lowering's to judge.
        if matches!(
            action.get::<LuaValue>("kind").map_err(lua_err)?,
            LuaValue::String(_)
        ) {
            continue;
        }
        if let Some(charge) =
            optional_table_field_lua(&action, "charge", &format!("{path}.charge"), true)?
        {
            validate_charge_interrupts_lua(&charge, &path)?;
            if let Some(charge) = raw_value_from_lua(LuaValue::Table(charge), CHARGE_BLOCK_DEPTH)? {
                check_charge(charge, &path, facts.has_viewmodel)?;
            }
        }
        for child in ["sounds", "emits"] {
            if let Some(object) =
                optional_table_field_lua(&action, child, &format!("{path}.{child}"), true)?
            {
                for field in if child == "sounds" {
                    ["fire", "impact"]
                } else {
                    ["activate", "impact"]
                } {
                    let value: LuaValue = object.get(field).map_err(lua_err)?;
                    if !matches!(value, LuaValue::Nil | LuaValue::String(_)) {
                        return Err(DescriptorError::InvalidShape {
                            reason: format!(
                                "`{path}.{child}.{field}` must be a string when supplied"
                            ),
                        });
                    }
                }
            }
        }
        let raw: LuaValue = action.get("steps").map_err(lua_err)?;
        let LuaValue::Table(steps) = raw else {
            return Err(DescriptorError::InvalidShape {
                reason: format!("`{path}.steps` must be an array"),
            });
        };
        let length = steps.raw_len();
        check_step_count(&format!("{path}.steps"), length, facts.melee)?;
        for entry in steps.clone().pairs::<LuaValue, LuaValue>() {
            let (key, _) = entry.map_err(lua_err)?;
            if !matches!(key, LuaValue::Integer(index) if index > 0 && index as usize <= length) {
                return Err(DescriptorError::InvalidShape {
                    reason: format!("`{path}.steps` must be a dense array"),
                });
            }
        }
        for index in 1..=length {
            let raw: LuaValue = steps.get(index).map_err(lua_err)?;
            validate_step(raw, &format!("{path}.steps[{}]", index - 1))?;
        }
    }
    Ok(())
}

fn validate_step(raw: LuaValue, path: &str) -> Result<(), DescriptorError> {
    let step = match &raw {
        LuaValue::Table(step) => step,
        LuaValue::String(text) => {
            return Err(step_is_a_string(path, &text.to_str().map_err(lua_err)?));
        }
        _ => {
            return Err(DescriptorError::InvalidShape {
                reason: format!("`{path}` must be an object"),
            });
        }
    };
    let kind = match step.get::<LuaValue>("kind").map_err(lua_err)? {
        LuaValue::String(kind) => Some(kind.to_str().map_err(lua_err)?.to_string()),
        _ => None,
    };
    if !step_is_a_strike(path, kind.as_deref())? {
        optional_table_field_lua(step, "scale", &format!("{path}.scale"), true)?;
        return Ok(());
    }
    match raw_value_from_lua(raw, STRIKE_BLOCK_DEPTH)? {
        Some(strike) => check_strike_step(strike, path),
        None => Ok(()),
    }
}

/// `charge.interruptedBy` reaches the JSON bridge only as a closed map of
/// booleans; the shared check gives both runtimes one diagnostic.
fn validate_charge_interrupts_lua(
    charge: &Table,
    action_path: &str,
) -> Result<(), DescriptorError> {
    let Some(interrupts) = optional_table_field_lua(
        charge,
        "interruptedBy",
        &format!("{action_path}.charge.interruptedBy"),
        true,
    )?
    else {
        return Ok(());
    };
    let mut entries = Vec::new();
    for entry in interrupts.pairs::<LuaValue, LuaValue>() {
        let (key, value) = entry.map_err(lua_err)?;
        let key = match key {
            LuaValue::String(key) => Some(key.to_str().map_err(lua_err)?.to_string()),
            _ => None,
        };
        let value = match value {
            LuaValue::Nil => RawInterruptValue::Absent,
            LuaValue::Boolean(_) => RawInterruptValue::Bool,
            _ => RawInterruptValue::Other,
        };
        entries.push(RawChargeInterrupt { key, value });
    }
    validate_charge_interrupts(action_path, entries)
}
