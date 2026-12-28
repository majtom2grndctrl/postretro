// Data-context descriptors: Lua entity-descriptor converters.
// See: context/lib/scripting.md

use std::sync::Arc;

use super::super::*;
use super::behavior::{normalize_behavior_selectors, validate_behavior_raw_fields_lua};
use super::equipment::equipment_from_lua;
use super::glow::glow_from_lua;
use super::mesh_mounts::{mounts_from_lua, reject_unknown_mesh_keys, string_map_from_lua};
use super::strict_block::raw_value_from_lua;
use postretro_entities::data_descriptors::mesh_owner_label;

/// Mirror of [`entity_descriptor_from_js`] for Luau tables. Shape:
/// `{ canonicalName?: string, ghost?: boolean, components?: { inventory?: { loadout?: string[] }, mesh?: MeshDescriptor, movement?: PlayerMovementDescriptor | NpcMovementDescriptor, lifeStates?: LifeStatesDescriptor, weapon?: WeaponDescriptor, weaponSpeed?: WeaponSpeedDescriptor, touchable?: TouchableDescriptor, health?: HealthDescriptor, faction?: string, tolerance?: number, behavior?: BehaviorGraphDescriptor, equipment?: EquipmentEntry[], arms?: ArmsDescriptor, light?: LightDescriptor, emitter?: BillboardEmitterComponent } }`.
///
/// `canonicalName` is optional; absence means the descriptor has no direct
/// map-placement form (see `EntityTypeDescriptor`).
pub fn entity_descriptor_from_lua(
    value: LuaValue,
) -> Result<EntityTypeDescriptor, DescriptorError> {
    // Keep the descriptor parser's faction and tolerance validation in parity
    // with the mod-manifest path, which retains the faction name for commit.
    let _ = entity_faction_name_from_lua(value.clone())?;
    let tolerance = entity_tolerance_from_lua(value.clone())?;
    let table = match value {
        LuaValue::Table(t) => t,
        other => {
            return Err(DescriptorError::InvalidShape {
                reason: format!("entity entry must be a table, got {}", other.type_name()),
            });
        }
    };
    let canonical_name = if table.contains_key("canonicalName").map_err(lua_err)? {
        let raw: LuaValue = table.get("canonicalName").map_err(lua_err)?;
        match raw {
            LuaValue::Nil => None,
            LuaValue::String(s) => Some(s.to_str().map_err(lua_err)?.to_string()),
            other => {
                return Err(DescriptorError::InvalidShape {
                    reason: format!(
                        "'canonicalName' must be a string, got {}",
                        other.type_name()
                    ),
                });
            }
        }
    } else {
        None
    };
    let ghost = ghost_flag_lua(&table, DESCRIPTOR_GHOST_PATH)?;
    let mut inventory = None;
    let mut light = None;
    let mut emitter = None;
    let mut movement = None;
    let mut npc_movement = None;
    let mut life_states = None;
    let mut weapon = None;
    let mut weapon_speed = None;
    let mut touchable = None;
    let mut mesh = None;
    let mut health = None;
    let mut behavior = None;
    let mut equipment = None;
    let mut arms = None;

    if table.contains_key("components").map_err(lua_err)? {
        let raw: LuaValue = table.get("components").map_err(lua_err)?;
        if !matches!(raw, LuaValue::Nil) {
            let components_table = match raw {
                LuaValue::Table(t) => t,
                other => {
                    return Err(DescriptorError::InvalidShape {
                        reason: format!("`components` must be a table, got {}", other.type_name()),
                    });
                }
            };
            if components_table
                .contains_key("inventory")
                .map_err(lua_err)?
            {
                let raw: LuaValue = components_table.get("inventory").map_err(lua_err)?;
                if !matches!(raw, LuaValue::Nil) {
                    let json = conv::lua_to_json(raw).map_err(lua_err)?;
                    inventory = Some(serde_json::from_value(json).map_err(|e| {
                        DescriptorError::InvalidShape {
                            reason: format!("`components.inventory` invalid: {e}"),
                        }
                    })?);
                }
            }
            if components_table.contains_key("mesh").map_err(lua_err)? {
                let raw: LuaValue = components_table.get("mesh").map_err(lua_err)?;
                if !matches!(raw, LuaValue::Nil) {
                    let mesh_table = match raw {
                        LuaValue::Table(t) => t,
                        other => {
                            return Err(DescriptorError::InvalidShape {
                                reason: format!(
                                    "`components.mesh` must be a table, got {}",
                                    other.type_name()
                                ),
                            });
                        }
                    };
                    mesh = Some(mesh_descriptor_from_lua(
                        &mesh_table,
                        &mesh_owner_label(canonical_name.as_deref()),
                    )?);
                }
            }
            if components_table.contains_key("movement").map_err(lua_err)? {
                let raw: LuaValue = components_table.get("movement").map_err(lua_err)?;
                if has_behavior_lua(&components_table)? {
                    npc_movement = raw_value_from_lua(raw, NPC_MOVEMENT_DEPTH)?
                        .map(npc_movement_from_value)
                        .transpose()?;
                } else if !matches!(raw, LuaValue::Nil) {
                    let m_table = match raw {
                        LuaValue::Table(t) => t,
                        other => {
                            return Err(DescriptorError::InvalidShape {
                                reason: format!(
                                    "`components.movement` must be a table, got {}",
                                    other.type_name()
                                ),
                            });
                        }
                    };
                    movement = Some(movement_descriptor_from_lua(&m_table)?);
                }
            }
            if components_table.contains_key("weapon").map_err(lua_err)? {
                let raw: LuaValue = components_table.get("weapon").map_err(lua_err)?;
                if !matches!(raw, LuaValue::Nil) {
                    weapon = Some(
                        super::weapon::weapon_descriptor_from_lua(raw)
                            .map_err(|error| in_descriptor(canonical_name.as_deref(), error))?,
                    );
                }
            }
            if components_table
                .contains_key("weaponSpeed")
                .map_err(lua_err)?
            {
                let raw: LuaValue = components_table.get("weaponSpeed").map_err(lua_err)?;
                if !matches!(raw, LuaValue::Nil) {
                    weapon_speed = Some(
                        super::weapon_speed::weapon_speed_from_lua(raw)
                            .map_err(|error| in_descriptor(canonical_name.as_deref(), error))?,
                    );
                }
            }
            arms = super::arms::arms_from_lua(&components_table)
                .map_err(|error| in_descriptor(canonical_name.as_deref(), error))?;
            if components_table
                .contains_key("touchable")
                .map_err(lua_err)?
            {
                let raw: LuaValue = components_table.get("touchable").map_err(lua_err)?;
                if !matches!(raw, LuaValue::Nil) {
                    let json = conv::lua_to_json(raw).map_err(lua_err)?;
                    let descriptor: TouchableDescriptor =
                        serde_json::from_value(json).map_err(|e| {
                            DescriptorError::InvalidShape {
                                reason: format!("`components.touchable` invalid: {e}"),
                            }
                        })?;
                    touchable = Some(descriptor.validate()?);
                }
            }
            if components_table.contains_key("health").map_err(lua_err)? {
                let raw: LuaValue = components_table.get("health").map_err(lua_err)?;
                if !matches!(raw, LuaValue::Nil) {
                    let json = conv::lua_to_json(raw).map_err(lua_err)?;
                    let descriptor: HealthDescriptor =
                        serde_json::from_value(json).map_err(|e| {
                            DescriptorError::InvalidShape {
                                reason: format!("`components.health` invalid: {e}"),
                            }
                        })?;
                    health = Some(descriptor.validate()?);
                }
            }
            if components_table.contains_key("ai").map_err(lua_err)? {
                let raw: LuaValue = components_table.get("ai").map_err(lua_err)?;
                if !matches!(raw, LuaValue::Nil) {
                    return Err(DescriptorError::InvalidShape {
                        reason:
                            "`components.ai` has been retired; author `components.behavior` instead"
                                .to_string(),
                    });
                }
            }
            if components_table.contains_key("behavior").map_err(lua_err)? {
                let raw: LuaValue = components_table.get("behavior").map_err(lua_err)?;
                if !matches!(raw, LuaValue::Nil) {
                    if let LuaValue::Table(behavior_table) = &raw {
                        validate_behavior_raw_fields_lua(behavior_table)?;
                    }
                    let mut json = conv::lua_to_json(raw).map_err(lua_err)?;
                    reject_moved_behavior_entries(&mut json)?;
                    normalize_behavior_selectors(&mut json)?;
                    lower_behavior(&mut json, canonical_name.as_deref())?;
                    let descriptor: BehaviorGraphDescriptor = serde_json::from_value(json)
                        .map_err(|e| DescriptorError::InvalidShape {
                            reason: format!("`components.behavior` invalid: {e}"),
                        })?;
                    behavior = Some(Arc::new(descriptor.validate()?));
                }
            }
            if components_table
                .contains_key("equipment")
                .map_err(lua_err)?
            {
                let raw: LuaValue = components_table.get("equipment").map_err(lua_err)?;
                if !matches!(raw, LuaValue::Nil) {
                    let owner = canonical_name.as_deref().unwrap_or("<unnamed>");
                    if behavior.is_none() {
                        log::warn!(
                            "[Scripting] archetype `{owner}`: components.equipment without behavior is ignored"
                        );
                    } else {
                        equipment = Some(equipment_from_lua(raw, owner, health.as_ref())?);
                    }
                }
            }
            if components_table
                .contains_key("lifeStates")
                .map_err(lua_err)?
            {
                let raw: LuaValue = components_table.get("lifeStates").map_err(lua_err)?;
                if !matches!(raw, LuaValue::Nil) {
                    life_states = Some(life_states_from_lua(
                        raw,
                        movement.as_ref(),
                        behavior.is_some(),
                    )?);
                }
            }
            if components_table.contains_key("light").map_err(lua_err)? {
                let raw: LuaValue = components_table.get("light").map_err(lua_err)?;
                if !matches!(raw, LuaValue::Nil) {
                    let json = conv::lua_to_json(raw).map_err(lua_err)?;
                    let descriptor: LightDescriptor =
                        serde_json::from_value(json).map_err(|e| {
                            DescriptorError::InvalidShape {
                                reason: format!("`components.light` invalid: {e}"),
                            }
                        })?;
                    light = Some(descriptor.validate()?);
                }
            }
            if components_table.contains_key("emitter").map_err(lua_err)? {
                let raw: LuaValue = components_table.get("emitter").map_err(lua_err)?;
                if !matches!(raw, LuaValue::Nil) {
                    let json = conv::lua_to_json(raw).map_err(lua_err)?;
                    let lit: BillboardEmitterComponentLit =
                        serde_json::from_value(json).map_err(|e| {
                            DescriptorError::InvalidShape {
                                reason: format!("`components.emitter` invalid: {e}"),
                            }
                        })?;
                    let validated =
                        lit.validate_into()
                            .map_err(|e| DescriptorError::InvalidShape {
                                reason: format!("`components.emitter` invalid: {e}"),
                            })?;
                    emitter = Some(validated);
                }
            }
        }
    }

    let descriptor = EntityTypeDescriptor {
        faction: None,
        tolerance,
        canonical_name,
        ghost,
        inventory,
        light,
        emitter,
        npc_movement,
        movement,
        life_states,
        weapon,
        weapon_speed,
        touchable,
        mesh,
        health,
        behavior,
        equipment,
        arms,
    };
    descriptor.validate_across_components()?;
    Ok(descriptor)
}

/// Read an optional per-archetype tolerance without treating an explicit zero
/// as omission. It is resolved only for brain-bearing descriptor spawns.
pub fn entity_tolerance_from_lua(value: LuaValue) -> Result<Option<f32>, DescriptorError> {
    let table = lua_table(value, "entity entry")?;
    if !table.contains_key("components").map_err(lua_err)? {
        return Ok(None);
    }
    let components: LuaValue = table.get("components").map_err(lua_err)?;
    let LuaValue::Table(components) = components else {
        if matches!(components, LuaValue::Nil) {
            return Ok(None);
        }
        return Err(DescriptorError::InvalidShape {
            reason: "`components` must be a table".to_string(),
        });
    };
    get_optional_f32_lua(&components, "tolerance")?
        .map(|value| validate_finite_f32(value, "components.tolerance"))
        .transpose()
}

/// Read an optional named faction without resolving it. Resolution belongs to
/// the complete manifest commit, after every declaration is known. A player
/// descriptor's faction is refused here.
pub fn entity_faction_name_from_lua(value: LuaValue) -> Result<Option<String>, DescriptorError> {
    let table = lua_table(value, "entity entry")?;
    if !table.contains_key("components").map_err(lua_err)? {
        return Ok(None);
    }
    let components: LuaValue = table.get("components").map_err(lua_err)?;
    let LuaValue::Table(components) = components else {
        if matches!(components, LuaValue::Nil) {
            return Ok(None);
        }
        return Err(DescriptorError::InvalidShape {
            reason: "`components` must be a table".to_string(),
        });
    };
    if !components.contains_key("faction").map_err(lua_err)? {
        return Ok(None);
    }
    let raw: LuaValue = components.get("faction").map_err(lua_err)?;
    let name = match raw {
        LuaValue::Nil => return Ok(None),
        LuaValue::String(value) => value.to_str().map_err(lua_err)?.to_string(),
        other => {
            return Err(DescriptorError::InvalidShape {
                reason: format!(
                    "`components.faction` must be a string when supplied, got {}",
                    other.type_name()
                ),
            });
        }
    };
    if name.is_empty() {
        return Err(DescriptorError::InvalidShape {
            reason: "`components.faction` must be a non-empty string when supplied".to_string(),
        });
    }
    let movement: LuaValue = components.get("movement").map_err(lua_err)?;
    if !matches!(movement, LuaValue::Nil) && !has_behavior_lua(&components)? {
        let canonical_name: Option<String> = table.get("canonicalName").unwrap_or_default();
        return Err(player_descriptor_faction_error(canonical_name.as_deref()));
    }
    Ok(Some(name))
}

/// Whether `components` authors `behavior`, which makes the descriptor an NPC
/// and its `movement` an NPC's.
fn has_behavior_lua(components: &Table) -> Result<bool, DescriptorError> {
    let behavior: LuaValue = components.get("behavior").map_err(lua_err)?;
    Ok(!matches!(behavior, LuaValue::Nil))
}

/// Reject a supplied unsupported VM value (function, userdata, thread) for an
/// optional presentation-only string field before Luau's generic JSON bridge
/// can coerce it to `null` and serde mistakes it for an omitted key. Shared by
/// the weapon-sound, handle-sound, and behavior-activity-sound guards.
pub(super) fn validate_optional_string_field_lua(
    table: &Table,
    field: &str,
    path: &str,
) -> Result<(), DescriptorError> {
    let raw: LuaValue = table.get(field).map_err(lua_err)?;
    if matches!(&raw, LuaValue::Nil | LuaValue::String(_)) {
        return Ok(());
    }
    Err(DescriptorError::InvalidShape {
        reason: format!(
            "`{path}` must be a string when supplied, got {}",
            raw.type_name()
        ),
    })
}

/// Mirror of [`mesh_descriptor_from_js`] for Luau tables: any other key
/// rejects load, naming it and `owner`. Gathers raw fields and delegates
/// validation to [`MeshDescriptor::build`].
pub fn mesh_descriptor_from_lua(
    table: &Table,
    owner: &str,
) -> Result<MeshDescriptor, DescriptorError> {
    reject_unknown_mesh_keys(owner, table)?;
    let model = get_required_string_lua(table, "model")?;

    let mut attachments = HashMap::new();
    if table.contains_key("attachments").map_err(lua_err)? {
        let raw: LuaValue = table.get("attachments").map_err(lua_err)?;
        attachments = string_map_from_lua(raw, "components.mesh.attachments")
            .map_err(|reason| DescriptorError::InvalidShape { reason })?;
    }

    let mounts = if table.contains_key("mounts").map_err(lua_err)? {
        let raw: LuaValue = table.get("mounts").map_err(lua_err)?;
        if matches!(raw, LuaValue::Nil) {
            None
        } else {
            Some(mounts_from_lua(owner, raw)?)
        }
    } else {
        None
    };

    let mut animations_present = false;
    let mut states = Vec::new();
    if table.contains_key("animations").map_err(lua_err)? {
        let raw: LuaValue = table.get("animations").map_err(lua_err)?;
        if !matches!(raw, LuaValue::Nil) {
            animations_present = true;
            let anim_table = match raw {
                LuaValue::Table(t) => t,
                other => {
                    return Err(DescriptorError::InvalidShape {
                        reason: format!(
                            "`components.mesh.animations` must be a table, got {}",
                            other.type_name()
                        ),
                    });
                }
            };
            // Iterate the map's (name → state-table) pairs.
            for pair in anim_table.pairs::<String, LuaValue>() {
                let (name, value) = pair.map_err(lua_err)?;
                let state_table = match value {
                    LuaValue::Table(t) => t,
                    other => {
                        return Err(DescriptorError::InvalidShape {
                            reason: format!(
                                "`components.mesh.animations.{name}` must be a table, got {}",
                                other.type_name()
                            ),
                        });
                    }
                };
                states.push(raw_animation_state_from_lua(&name, &state_table)?);
            }
        }
    }

    let default_state = if table.contains_key("defaultState").map_err(lua_err)? {
        let raw: LuaValue = table.get("defaultState").map_err(lua_err)?;
        match raw {
            LuaValue::Nil => None,
            LuaValue::String(s) => Some(s.to_str().map_err(lua_err)?.to_string()),
            other => {
                return Err(DescriptorError::InvalidShape {
                    reason: format!("'defaultState' must be a string, got {}", other.type_name()),
                });
            }
        }
    } else {
        None
    };

    let shadow_bias_scale = get_optional_f32_lua(table, "shadowBiasScale")?;
    let shadow_only = get_optional_bool_lua(table, "shadowOnly")?.unwrap_or(false);

    // Optional `locomotion` block: `{ speedScale?: bool }`. Absent block ⇒ None
    // ⇒ the runtime `speed_scale = true` default; `speedScale` itself defaults
    // to `true` when the block is present but omits the field.
    let locomotion = if table.contains_key("locomotion").map_err(lua_err)? {
        let raw: LuaValue = table.get("locomotion").map_err(lua_err)?;
        match raw {
            LuaValue::Nil => None,
            LuaValue::Table(loco_table) => Some(LocomotionDescriptor::from_optional_speed_scale(
                get_optional_bool_lua(&loco_table, "speedScale")?,
            )),
            other => {
                return Err(DescriptorError::InvalidShape {
                    reason: format!(
                        "`components.mesh.locomotion` must be a table, got {}",
                        other.type_name()
                    ),
                });
            }
        }
    } else {
        None
    };

    MeshDescriptor::build(
        RawMeshDescriptor {
            model,
            attachments,
            states,
            default_state,
            animations_present,
            locomotion,
            shadow_bias_scale,
            shadow_only,
            mounts,
            glow: glow_from_lua(table, "components.mesh")?,
        },
        owner,
    )
}

/// Gather one animation-state entry from a Luau table. Mirrors
/// [`raw_animation_state_from_js`]: `loop` defaults to `false`, `crossfadeMs`
/// to [`DEFAULT_CROSSFADE_MS`], `interrupt` read raw.
pub fn raw_animation_state_from_lua(
    name: &str,
    table: &Table,
) -> Result<RawAnimationState, DescriptorError> {
    let clip = get_required_string_lua(table, "clip")?;
    let looping = get_optional_bool_lua(table, "loop")?.unwrap_or(false);
    let crossfade_ms = get_optional_f32_lua(table, "crossfadeMs")?.unwrap_or(DEFAULT_CROSSFADE_MS);
    // Optional per-state `travelSpeed` override, read raw here; positivity /
    // finiteness is validated in `MeshDescriptor::build`.
    let travel_speed = get_optional_f32_lua(table, "travelSpeed")?;
    // Optional per-state rate policy, read raw; `maxPlaybackRate` and
    // `playbackRate` bounds are validated in `MeshDescriptor::build`.
    let max_playback_rate = get_optional_f32_lua(table, "maxPlaybackRate")?;
    let scale_with_speed = get_optional_bool_lua(table, "scaleWithSpeed")?;
    let playback_rate = get_optional_f32_lua(table, "playbackRate")?;
    let interrupt = if table.contains_key("interrupt").map_err(lua_err)? {
        let raw: LuaValue = table.get("interrupt").map_err(lua_err)?;
        match raw {
            LuaValue::Nil => None,
            LuaValue::String(s) => Some(s.to_str().map_err(lua_err)?.to_string()),
            other => {
                return Err(DescriptorError::InvalidShape {
                    reason: format!("'interrupt' must be a string, got {}", other.type_name()),
                });
            }
        }
    } else {
        None
    };
    Ok(RawAnimationState {
        name: name.to_string(),
        clip,
        looping,
        crossfade_ms,
        interrupt,
        travel_speed,
        max_playback_rate,
        scale_with_speed,
        playback_rate,
        glow: glow_from_lua(table, &format!("components.mesh.animations.{name}"))?,
    })
}
