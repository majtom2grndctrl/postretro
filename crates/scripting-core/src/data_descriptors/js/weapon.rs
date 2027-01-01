// Weapon-only raw VM guards and descriptor lowering.
use super::super::strict_block::inherited_key;
use super::super::*;
use super::glow::weapon_glows_from_js;
use super::strict_block::{
    field_from_js, has_own_string_key_js, own_field_from_js, raw_value_from_js,
};

pub(super) fn weapon_descriptor_from_js<'js>(
    ctx: &Ctx<'js>,
    raw: JsValue<'js>,
) -> Result<WeaponDescriptor, DescriptorError> {
    let mut viewmodel_motion = None;
    let mut clips = None;
    let mut glows = WeaponGlows::default();
    if let Some(weapon) = raw.as_object() {
        if has_own_string_key_js(weapon, "resource")? {
            let raw_resource: JsValue = weapon.get("resource").map_err(js_err)?;
            if !raw_resource.is_undefined() {
                return Err(DescriptorError::InvalidShape {
                    reason: "`components.weapon.resource` retired; use `components.weapon.ammo` or `components.weapon.heat`".to_string(),
                });
            }
        }
        viewmodel_motion = weapon_motion_from_js(weapon)?;
        let has_viewmodel = has_viewmodel_js(weapon)?;
        clips = weapon_clips_from_js(weapon, has_viewmodel)?;
        glows = weapon_glows_from_js(weapon)?;
        validate_optional_weapon_model_paths_js(weapon)?;
        validate_optional_weapon_placement_shape_js(weapon)?;
        validate_optional_projectile_shapes_js(weapon)?;
        if let Some(knockback) = field_from_js(weapon, "knockback", KNOCKBACK_BLOCK_DEPTH)? {
            check_knockback(knockback, "components.weapon.knockback")?;
        }
        let resolution: JsValue = weapon.get("resolution").map_err(js_err)?;
        let melee = match resolution.as_string() {
            Some(text) => text.to_string().map_err(js_err)? == "melee",
            None => false,
        };
        let facts = WeaponFacts {
            melee,
            has_viewmodel,
        };
        validate_activation_shapes(weapon, "components.weapon", facts)?;
        validate_mode_shapes(weapon, facts)?;
    }
    let mut json = conv::js_to_json(ctx, raw).map_err(js_err)?;
    // Already validated from the raw value; the bridge would have dropped or
    // rewritten what the strict checks judge.
    if let Some(weapon) = json.as_object_mut() {
        weapon.remove(WEAPON_MOTION_KEY);
        weapon.remove(WEAPON_CLIPS_KEY);
        weapon.remove(GLOW_KEY);
    }
    let impact = take_weapon_impact(&mut json)?;
    // Before any other lowering: a mode named in more than one place is compared as
    // authored, nulls and all.
    lower_weapon_attack_modes(&mut json)?;
    drop_checked_nulls(&mut json);
    lower_projectile_trails(&mut json)?;
    lower_quick_melee(&mut json, "components.weapon")?;
    // A `null` opt-in reads as omitted, as Luau `nil` does; serde's default
    // covers only a missing key.
    if let Some(projectile) = json.get_mut("projectile").and_then(|p| p.as_object_mut())
        && projectile
            .get("ghost")
            .is_some_and(serde_json::Value::is_null)
    {
        projectile.remove("ghost");
    }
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

fn weapon_motion_from_js(
    weapon: &Object<'_>,
) -> Result<Option<ViewmodelMotionDescriptor>, DescriptorError> {
    let value = own_field_from_js(
        weapon,
        WEAPON_MOTION_KEY,
        MOTION_BLOCK_DEPTH,
        inherited_weapon_motion,
    )?;
    viewmodel_motion_from_value(value, WEAPON_MOTION_PATH)
}

fn weapon_clips_from_js(
    weapon: &Object<'_>,
    has_viewmodel: bool,
) -> Result<Option<WeaponClips>, DescriptorError> {
    let value = own_field_from_js(
        weapon,
        WEAPON_CLIPS_KEY,
        CLIPS_BLOCK_DEPTH,
        inherited_weapon_clips,
    )?;
    weapon_clips_from_value(value, has_viewmodel)
}

/// The bridge carries only own keys, so an inherited `viewmodel` is none.
fn has_viewmodel_js(weapon: &Object<'_>) -> Result<bool, DescriptorError> {
    let viewmodel: JsValue = weapon.get("viewmodel").map_err(js_err)?;
    Ok(!viewmodel.is_null()
        && !viewmodel.is_undefined()
        && has_own_string_key_js(weapon, "viewmodel")?)
}

/// Reject unsupported VM values before the JSON bridge turns them into null
/// and silently disables the authored weapon presentation.
fn validate_optional_weapon_model_paths_js<'js>(
    weapon: &Object<'js>,
) -> Result<(), DescriptorError> {
    if !weapon.contains_key("viewmodel").map_err(js_err)? {
        return Ok(());
    }
    let raw: JsValue = weapon.get("viewmodel").map_err(js_err)?;
    if raw.is_null() || raw.is_undefined() || raw.as_string().is_some() {
        return Ok(());
    }
    Err(DescriptorError::InvalidShape {
        reason: "`components.weapon.viewmodel` must be a string when supplied".to_string(),
    })
}

/// Placement is an authored presentation contract, so a supplied unsupported
/// VM value must not cross the JSON bridge as `null` and silently become an
/// omitted placement.
fn validate_optional_weapon_placement_shape_js<'js>(
    weapon: &Object<'js>,
) -> Result<(), DescriptorError> {
    optional_object_field_js(weapon, "placement", "components.weapon.placement", true)?;
    Ok(())
}

fn validate_optional_projectile_shapes_js<'js>(
    weapon: &Object<'js>,
) -> Result<(), DescriptorError> {
    let Some(projectile) =
        optional_object_field_js(weapon, "projectile", "components.weapon.projectile", false)?
    else {
        return Ok(());
    };
    ghost_flag_js(&projectile, PROJECTILE_GHOST_PATH)?;
    let Some(visual) = optional_object_field_js(
        &projectile,
        "visual",
        "components.weapon.projectile.visual",
        false,
    )?
    else {
        return Ok(());
    };
    optional_object_field_js(
        &visual,
        "trail",
        "components.weapon.projectile.visual.trail",
        true,
    )?;
    Ok(())
}

fn optional_object_field_js<'js>(
    parent: &Object<'js>,
    field: &str,
    path: &str,
    reject_malformed: bool,
) -> Result<Option<Object<'js>>, DescriptorError> {
    if !parent.contains_key(field).map_err(js_err)? {
        return Ok(None);
    }
    let raw: JsValue = parent.get(field).map_err(js_err)?;
    if raw.is_null() || raw.is_undefined() {
        return Ok(None);
    }
    if raw.type_of() != rquickjs::Type::Object {
        if reject_malformed {
            return Err(DescriptorError::InvalidShape {
                reason: format!("`{path}` must be an object when supplied"),
            });
        }
        return Ok(None);
    }
    Ok(raw.as_object().cloned())
}

/// Each listed mode handle's lanes and clips get the weapon's raw-value checks;
/// anything else in `modes` is left to lowering, which names it.
fn validate_mode_shapes(weapon: &Object<'_>, facts: WeaponFacts) -> Result<(), DescriptorError> {
    let shared = facts.of_a_shared_mode();
    let raw: JsValue = weapon.get("modes").map_err(js_err)?;
    let Some(modes) = raw.as_array() else {
        return Ok(());
    };
    for index in 0..modes.len() {
        let raw: JsValue = modes.get(index).map_err(js_err)?;
        if raw.type_of() == rquickjs::Type::Object
            && let Some(mode) = raw.as_object()
        {
            let path = format!("components.weapon.modes[{index}]");
            validate_activation_shapes(mode, &path, shared)?;
            let inherited = || inherited_key(&path, WEAPON_CLIPS_KEY);
            let clips = own_field_from_js(mode, WEAPON_CLIPS_KEY, CLIPS_BLOCK_DEPTH, inherited)?;
            check_mode_clips(clips, &path)?;
        }
    }
    Ok(())
}

/// `parent` is a weapon or a mode handle; `prefix` names it.
fn validate_activation_shapes(
    parent: &Object<'_>,
    prefix: &str,
    facts: WeaponFacts,
) -> Result<(), DescriptorError> {
    for lane in ["primary", "secondary"] {
        let path = format!("{prefix}.{lane}");
        let Some(action) = optional_object_field_js(parent, lane, &path, true)? else {
            continue;
        };
        // An alt-fire route (or a misplaced handle) is lowering's to judge.
        let kind: JsValue = action.get("kind").map_err(js_err)?;
        if kind.as_string().is_some() {
            continue;
        }
        if let Some(charge) =
            optional_object_field_js(&action, "charge", &format!("{path}.charge"), true)?
        {
            validate_charge_interrupts_js(&charge, &path)?;
            if let Some(charge) = raw_value_from_js(charge.into_value(), CHARGE_BLOCK_DEPTH)? {
                check_charge(charge, &path, facts.has_viewmodel)?;
            }
        }
        for child in ["sounds", "emits"] {
            if let Some(object) =
                optional_object_field_js(&action, child, &format!("{path}.{child}"), true)?
            {
                for field in if child == "sounds" {
                    ["fire", "impact"]
                } else {
                    ["activate", "impact"]
                } {
                    let value: JsValue = object.get(field).map_err(js_err)?;
                    if !value.is_null() && !value.is_undefined() && value.as_string().is_none() {
                        return Err(DescriptorError::InvalidShape {
                            reason: format!(
                                "`{path}.{child}.{field}` must be a string when supplied"
                            ),
                        });
                    }
                }
            }
        }
        let raw: JsValue = action.get("steps").map_err(js_err)?;
        let Some(steps) = raw.as_array() else {
            return Err(DescriptorError::InvalidShape {
                reason: format!("`{path}.steps` must be an array"),
            });
        };
        check_step_count(&format!("{path}.steps"), steps.len(), facts.melee)?;
        for index in 0..steps.len() {
            let raw: JsValue = steps.get(index).map_err(js_err)?;
            validate_step(raw, &format!("{path}.steps[{index}]"))?;
        }
    }
    Ok(())
}

fn validate_step(raw: JsValue<'_>, path: &str) -> Result<(), DescriptorError> {
    if let Some(text) = raw.as_string() {
        return Err(step_is_a_string(path, &text.to_string().map_err(js_err)?));
    }
    let step = match raw.as_object() {
        Some(step) if raw.type_of() == rquickjs::Type::Object => step,
        _ => {
            return Err(DescriptorError::InvalidShape {
                reason: format!("`{path}` must be an object"),
            });
        }
    };
    let kind: JsValue = step.get("kind").map_err(js_err)?;
    let kind = kind
        .as_string()
        .map(|kind| kind.to_string())
        .transpose()
        .map_err(js_err)?;
    if !step_is_a_strike(path, kind.as_deref())? {
        optional_object_field_js(step, "scale", &format!("{path}.scale"), true)?;
        return Ok(());
    }
    match raw_value_from_js(raw, STRIKE_BLOCK_DEPTH)? {
        Some(strike) => check_strike_step(strike, path),
        None => Ok(()),
    }
}

/// `charge.interruptedBy` reaches the JSON bridge only as a closed map of
/// booleans; the shared check gives both runtimes one diagnostic.
fn validate_charge_interrupts_js(
    charge: &Object<'_>,
    action_path: &str,
) -> Result<(), DescriptorError> {
    let Some(interrupts) = optional_object_field_js(
        charge,
        "interruptedBy",
        &format!("{action_path}.charge.interruptedBy"),
        true,
    )?
    else {
        return Ok(());
    };
    let mut entries = Vec::new();
    for key in interrupts.keys::<String>() {
        let key = key.map_err(js_err)?;
        let value: JsValue = interrupts.get(key.as_str()).map_err(js_err)?;
        let value = if value.is_undefined() {
            RawInterruptValue::Absent
        } else if value.as_bool().is_some() {
            RawInterruptValue::Bool
        } else {
            RawInterruptValue::Other
        };
        entries.push(RawChargeInterrupt {
            key: Some(key),
            value,
        });
    }
    validate_charge_interrupts(action_path, entries)
}
