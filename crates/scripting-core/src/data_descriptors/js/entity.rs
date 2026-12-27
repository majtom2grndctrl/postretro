// Data-context descriptors: JS entity-descriptor converters.
// See: context/lib/scripting.md

use super::super::*;
use super::behavior::validate_handle_fields_js;
use super::equipment::equipment_from_js;
use super::glow::glow_from_js;
use super::mesh_mounts::{mounts_from_js, reject_unknown_mesh_keys, string_map_from_js};
use super::strict_block::raw_value_from_js;
use postretro_entities::data_descriptors::mesh_owner_label;
use rquickjs::object::Filter;

/// Deserialize an entity-type descriptor from a JS object. Shape:
/// `{ canonicalName?: string, ghost?: boolean, components?: { inventory?: { loadout?: string[] }, mesh?: MeshDescriptor, movement?: PlayerMovementDescriptor | NpcMovementDescriptor, lifeStates?: LifeStatesDescriptor, weapon?: WeaponDescriptor, weaponSpeed?: WeaponSpeedDescriptor, touchable?: TouchableDescriptor, health?: HealthDescriptor, faction?: string, tolerance?: number, behavior?: BehaviorGraphDescriptor, equipment?: EquipmentEntry[], arms?: ArmsDescriptor, light?: LightDescriptor, emitter?: BillboardEmitterComponent } }`.
/// Most component data uses the JSON bridge and serde. Life states and
/// equipment use schema-aware raw adapters so unknown keys and empty objects
/// reach validation.
///
/// `canonicalName` is optional; absence means the descriptor has no direct
/// map-placement form (see `EntityTypeDescriptor`).
pub fn entity_descriptor_from_js<'js>(
    ctx: &Ctx<'js>,
    value: JsValue<'js>,
) -> Result<EntityTypeDescriptor, DescriptorError> {
    // Validate the faction and tolerance wire fields here too so direct
    // descriptor parsing has the same contract as the mod-manifest path.
    // Manifest parsing retains the faction name for commit-time resolution.
    let _ = entity_faction_name_from_js(value.clone())?;
    let tolerance = entity_tolerance_from_js(value.clone())?;
    let obj = Object::from_value(value).map_err(|_| DescriptorError::InvalidShape {
        reason: "entity entry must be an object".to_string(),
    })?;
    let canonical_name = if obj.contains_key("canonicalName").map_err(js_err)? {
        let raw: JsValue = obj.get("canonicalName").map_err(js_err)?;
        if raw.is_null() || raw.is_undefined() {
            None
        } else {
            Some(String::from_js_value_required(raw, "canonicalName")?)
        }
    } else {
        None
    };
    let ghost = ghost_flag_js(&obj, DESCRIPTOR_GHOST_PATH)?;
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

    if obj.contains_key("components").map_err(js_err)? {
        let components_val: JsValue = obj.get("components").map_err(js_err)?;
        if !components_val.is_null() && !components_val.is_undefined() {
            let components_obj =
                Object::from_value(components_val).map_err(|_| DescriptorError::InvalidShape {
                    reason: "`components` must be an object".to_string(),
                })?;
            if components_obj.contains_key("inventory").map_err(js_err)? {
                let raw: JsValue = components_obj.get("inventory").map_err(js_err)?;
                if !raw.is_null() && !raw.is_undefined() {
                    let json = conv::js_to_json(ctx, raw).map_err(js_err)?;
                    inventory = Some(
                        inventory_from_json(json)
                            .map_err(|error| in_descriptor(canonical_name.as_deref(), error))?,
                    );
                }
            }
            if components_obj.contains_key("mesh").map_err(js_err)? {
                let raw: JsValue = components_obj.get("mesh").map_err(js_err)?;
                if !raw.is_null() && !raw.is_undefined() {
                    let mesh_obj =
                        Object::from_value(raw).map_err(|_| DescriptorError::InvalidShape {
                            reason: "`components.mesh` must be an object".to_string(),
                        })?;
                    mesh = Some(mesh_descriptor_from_js(
                        &mesh_obj,
                        &mesh_owner_label(canonical_name.as_deref()),
                    )?);
                }
            }
            if components_obj.contains_key("movement").map_err(js_err)? {
                let raw: JsValue = components_obj.get("movement").map_err(js_err)?;
                if has_behavior_js(&components_obj)? {
                    npc_movement = raw_value_from_js(raw, NPC_MOVEMENT_DEPTH)?
                        .map(npc_movement_from_value)
                        .transpose()?;
                } else if !raw.is_null() && !raw.is_undefined() {
                    let m_obj =
                        Object::from_value(raw).map_err(|_| DescriptorError::InvalidShape {
                            reason: "`components.movement` must be an object".to_string(),
                        })?;
                    movement = Some(movement_descriptor_from_js(ctx, &m_obj)?);
                }
            }
            if components_obj.contains_key("weapon").map_err(js_err)? {
                let raw: JsValue = components_obj.get("weapon").map_err(js_err)?;
                if !raw.is_null() && !raw.is_undefined() {
                    weapon = Some(
                        super::weapon::weapon_descriptor_from_js(ctx, raw)
                            .map_err(|error| in_descriptor(canonical_name.as_deref(), error))?,
                    );
                }
            }
            if components_obj.contains_key("weaponSpeed").map_err(js_err)? {
                let raw: JsValue = components_obj.get("weaponSpeed").map_err(js_err)?;
                if !raw.is_null() && !raw.is_undefined() {
                    weapon_speed = Some(
                        super::weapon_speed::weapon_speed_from_js(ctx, raw)
                            .map_err(|error| in_descriptor(canonical_name.as_deref(), error))?,
                    );
                }
            }
            arms = super::arms::arms_from_js(&components_obj)
                .map_err(|error| in_descriptor(canonical_name.as_deref(), error))?;
            if components_obj.contains_key("touchable").map_err(js_err)? {
                let raw: JsValue = components_obj.get("touchable").map_err(js_err)?;
                if !raw.is_null() && !raw.is_undefined() {
                    let json = conv::js_to_json(ctx, raw).map_err(js_err)?;
                    let descriptor: TouchableDescriptor =
                        serde_json::from_value(json).map_err(|e| {
                            DescriptorError::InvalidShape {
                                reason: format!("`components.touchable` invalid: {e}"),
                            }
                        })?;
                    touchable = Some(descriptor.validate()?);
                }
            }
            if components_obj.contains_key("health").map_err(js_err)? {
                let raw: JsValue = components_obj.get("health").map_err(js_err)?;
                if !raw.is_null() && !raw.is_undefined() {
                    let json = conv::js_to_json(ctx, raw).map_err(js_err)?;
                    let descriptor: HealthDescriptor =
                        serde_json::from_value(json).map_err(|e| {
                            DescriptorError::InvalidShape {
                                reason: format!("`components.health` invalid: {e}"),
                            }
                        })?;
                    health = Some(descriptor.validate()?);
                }
            }
            if has_own_string_key(&components_obj, "ai")? {
                return Err(DescriptorError::InvalidShape {
                    reason:
                        "`components.ai` has been retired; author `components.behavior` instead"
                            .to_string(),
                });
            }
            if components_obj.contains_key("behavior").map_err(js_err)? {
                let raw: JsValue = components_obj.get("behavior").map_err(js_err)?;
                if !raw.is_null() && !raw.is_undefined() {
                    let mut json = conv::js_to_json(ctx, raw.clone()).map_err(js_err)?;
                    validate_handle_fields_js(&raw, "components.behavior")?;
                    reject_moved_behavior_entries(&mut json)?;
                    reject_object_where_move_selector_belongs(&json)?;
                    lower_behavior(&mut json, canonical_name.as_deref())?;
                    let descriptor: BehaviorGraphDescriptor = serde_json::from_value(json)
                        .map_err(|e| DescriptorError::InvalidShape {
                            reason: format!("`components.behavior` invalid: {e}"),
                        })?;
                    behavior = Some(descriptor.validate()?);
                }
            }
            if components_obj.contains_key("equipment").map_err(js_err)? {
                let raw: JsValue = components_obj.get("equipment").map_err(js_err)?;
                if !raw.is_null() && !raw.is_undefined() {
                    let owner = canonical_name.as_deref().unwrap_or("<unnamed>");
                    if behavior.is_none() {
                        log::warn!(
                            "[Scripting] archetype `{owner}`: components.equipment without behavior is ignored"
                        );
                    } else {
                        equipment = Some(equipment_from_js(ctx, raw, owner, health.as_ref())?);
                    }
                }
            }
            if components_obj.contains_key("lifeStates").map_err(js_err)? {
                let raw: JsValue = components_obj.get("lifeStates").map_err(js_err)?;
                if !raw.is_null() && !raw.is_undefined() {
                    life_states = Some(life_states_from_js(
                        raw,
                        movement.as_ref(),
                        behavior.is_some(),
                    )?);
                }
            }
            if components_obj.contains_key("light").map_err(js_err)? {
                let raw: JsValue = components_obj.get("light").map_err(js_err)?;
                if !raw.is_null() && !raw.is_undefined() {
                    let json = conv::js_to_json(ctx, raw).map_err(js_err)?;
                    let descriptor: LightDescriptor =
                        serde_json::from_value(json).map_err(|e| {
                            DescriptorError::InvalidShape {
                                reason: format!("`components.light` invalid: {e}"),
                            }
                        })?;
                    light = Some(descriptor.validate()?);
                }
            }
            if components_obj.contains_key("emitter").map_err(js_err)? {
                let raw: JsValue = components_obj.get("emitter").map_err(js_err)?;
                if !raw.is_null() && !raw.is_undefined() {
                    let json = conv::js_to_json(ctx, raw).map_err(js_err)?;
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
pub fn entity_tolerance_from_js<'js>(value: JsValue<'js>) -> Result<Option<f32>, DescriptorError> {
    let obj = Object::from_value(value).map_err(|_| DescriptorError::InvalidShape {
        reason: "entity entry must be an object".to_string(),
    })?;
    if !obj.contains_key("components").map_err(js_err)? {
        return Ok(None);
    }
    let components: JsValue = obj.get("components").map_err(js_err)?;
    if components.is_null() || components.is_undefined() {
        return Ok(None);
    }
    let components = Object::from_value(components).map_err(|_| DescriptorError::InvalidShape {
        reason: "`components` must be an object".to_string(),
    })?;
    get_optional_f32_js(&components, "tolerance")?
        .map(|value| validate_finite_f32(value, "components.tolerance"))
        .transpose()
}

/// Read the optional named faction from an entity descriptor without resolving
/// it. Resolution needs the complete manifest faction registry and therefore
/// happens only at the atomic manifest commit. A player descriptor's faction
/// is refused here.
pub fn entity_faction_name_from_js<'js>(
    value: JsValue<'js>,
) -> Result<Option<String>, DescriptorError> {
    let obj = Object::from_value(value).map_err(|_| DescriptorError::InvalidShape {
        reason: "entity entry must be an object".to_string(),
    })?;
    if !obj.contains_key("components").map_err(js_err)? {
        return Ok(None);
    }
    let components: JsValue = obj.get("components").map_err(js_err)?;
    if components.is_null() || components.is_undefined() {
        return Ok(None);
    }
    let components = Object::from_value(components).map_err(|_| DescriptorError::InvalidShape {
        reason: "`components` must be an object".to_string(),
    })?;
    if !components.contains_key("faction").map_err(js_err)? {
        return Ok(None);
    }
    let raw: JsValue = components.get("faction").map_err(js_err)?;
    if raw.is_null() || raw.is_undefined() {
        return Ok(None);
    }
    let name = String::from_js_value_required(raw, "components.faction")?;
    if name.is_empty() {
        return Err(DescriptorError::InvalidShape {
            reason: "`components.faction` must be a non-empty string when supplied".to_string(),
        });
    }
    let movement: JsValue = components.get("movement").map_err(js_err)?;
    if !movement.is_null() && !movement.is_undefined() && !has_behavior_js(&components)? {
        let canonical_name: Option<String> = obj.get("canonicalName").unwrap_or_default();
        return Err(player_descriptor_faction_error(canonical_name.as_deref()));
    }
    Ok(Some(name))
}

/// Whether `components` authors `behavior`, which makes the descriptor an NPC
/// and its `movement` an NPC's.
fn has_behavior_js(components: &Object<'_>) -> Result<bool, DescriptorError> {
    let behavior: JsValue = components.get("behavior").map_err(js_err)?;
    Ok(!behavior.is_null() && !behavior.is_undefined())
}

/// `Object::contains_key` follows the JavaScript prototype chain. The migration
/// boundary deliberately rejects only an own legacy key: inherited data is not
/// authored descriptor content, while an own `null` or `undefined` key is.
fn has_own_string_key(object: &Object<'_>, wanted: &str) -> Result<bool, DescriptorError> {
    object
        .own_keys::<String>(Filter::new().string())
        .try_fold(false, |found, key| {
            Ok(found || key.map_err(js_err)? == wanted)
        })
}

/// JavaScript distinguishes arrays from objects. A `move` layer is always a
/// selector list, so name its path rather than leaving serde to report an
/// unhelpful untagged-enum failure. Nested graph layers are objects and recurse
/// through the same check.
fn reject_object_where_move_selector_belongs(
    json: &serde_json::Value,
) -> Result<(), DescriptorError> {
    fn visit(envelope: &serde_json::Value, path: &str) -> Result<(), DescriptorError> {
        let Some(activities) = envelope
            .get("activities")
            .and_then(|value| value.as_object())
        else {
            return Ok(());
        };
        for (activity_name, activity) in activities {
            let activity_path = format!("{path}.activities.{activity_name}");
            let Some(layers) = activity.get("layers").and_then(|value| value.as_object()) else {
                continue;
            };
            for (layer_name, layer) in layers {
                let layer_path = format!("{activity_path}.layers.{layer_name}");
                if layer_name == "move" && layer.is_object() {
                    return Err(DescriptorError::InvalidShape {
                        reason: format!(
                            "`{layer_path}` must be an array selector ending in a MotionVerb fallback"
                        ),
                    });
                }
                if layer.is_object() {
                    visit(layer, &layer_path)?;
                }
            }
        }
        Ok(())
    }

    visit(json, "components.behavior")
}

/// Parse a `components.mesh` object (JS). Shape:
/// `{ model: string, attachments?: { [socket]: string }, animations?: { [state]: { clip, loop?, crossfadeMs?, interrupt? } }, defaultState?: string, mounts?: ({ item: string, attachments?: { [socket]: string }, holstered?: { [socket]: string } } | { item: string, muzzleSocket: string })[] }`, where `item` names a weapon or gear item.
/// Any other own key rejects load. `owner` names the character in those
/// errors and in the weapon-mount rules. Gathers raw fields and delegates
/// validation to [`MeshDescriptor::build`] so both FFI paths share identical
/// rules.
pub fn mesh_descriptor_from_js<'js>(
    obj: &Object<'js>,
    owner: &str,
) -> Result<MeshDescriptor, DescriptorError> {
    reject_unknown_mesh_keys(owner, obj)?;
    let model = get_required_string_js(obj, "model")?;

    let mut attachments = HashMap::new();
    if obj.contains_key("attachments").map_err(js_err)? {
        let raw: JsValue = obj.get("attachments").map_err(js_err)?;
        attachments = string_map_from_js(raw, "components.mesh.attachments")
            .map_err(|reason| DescriptorError::InvalidShape { reason })?;
    }

    let mounts = if obj.contains_key("mounts").map_err(js_err)? {
        let raw: JsValue = obj.get("mounts").map_err(js_err)?;
        if raw.is_null() || raw.is_undefined() {
            None
        } else {
            Some(mounts_from_js(owner, raw)?)
        }
    } else {
        None
    };

    let mut animations_present = false;
    let mut states = Vec::new();
    if obj.contains_key("animations").map_err(js_err)? {
        let raw: JsValue = obj.get("animations").map_err(js_err)?;
        if !raw.is_null() && !raw.is_undefined() {
            animations_present = true;
            let anim_obj = Object::from_value(raw).map_err(|_| DescriptorError::InvalidShape {
                reason: "`components.mesh.animations` must be an object".to_string(),
            })?;
            // Iterate the map's own (name → state-object) entries.
            for entry in anim_obj.props::<String, JsValue>() {
                let (name, value) = entry.map_err(js_err)?;
                let state_obj =
                    Object::from_value(value).map_err(|_| DescriptorError::InvalidShape {
                        reason: format!("`components.mesh.animations.{name}` must be an object"),
                    })?;
                states.push(raw_animation_state_from_js(&name, &state_obj)?);
            }
        }
    }

    let default_state = if obj.contains_key("defaultState").map_err(js_err)? {
        let raw: JsValue = obj.get("defaultState").map_err(js_err)?;
        if raw.is_null() || raw.is_undefined() {
            None
        } else {
            Some(String::from_js_value_required(raw, "defaultState")?)
        }
    } else {
        None
    };

    let shadow_bias_scale = get_optional_f32_js(obj, "shadowBiasScale")?;
    let shadow_only = get_optional_bool_js(obj, "shadowOnly")?.unwrap_or(false);

    // Optional `locomotion` block: `{ speedScale?: bool }`. Absent block ⇒ None
    // ⇒ the runtime `speed_scale = true` default; `speedScale` itself defaults
    // to `true` when the block is present but omits the field.
    let locomotion = if obj.contains_key("locomotion").map_err(js_err)? {
        let raw: JsValue = obj.get("locomotion").map_err(js_err)?;
        if raw.is_null() || raw.is_undefined() {
            None
        } else {
            let loco_obj = Object::from_value(raw).map_err(|_| DescriptorError::InvalidShape {
                reason: "`components.mesh.locomotion` must be an object".to_string(),
            })?;
            Some(LocomotionDescriptor::from_optional_speed_scale(
                get_optional_bool_js(&loco_obj, "speedScale")?,
            ))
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
            glow: glow_from_js(obj, "components.mesh")?,
        },
        owner,
    )
}

/// Gather one animation-state entry from a JS object. `loop` defaults to
/// `false`, `crossfadeMs` to [`DEFAULT_CROSSFADE_MS`],
/// `interrupt` is read raw (absent ⇒ `None`). Validation is deferred to
/// [`MeshDescriptor::build`].
pub fn raw_animation_state_from_js<'js>(
    name: &str,
    obj: &Object<'js>,
) -> Result<RawAnimationState, DescriptorError> {
    let clip = get_required_string_js(obj, "clip")?;
    let looping = get_optional_bool_js(obj, "loop")?.unwrap_or(false);
    let crossfade_ms = get_optional_f32_js(obj, "crossfadeMs")?.unwrap_or(DEFAULT_CROSSFADE_MS);
    // Optional per-state `travelSpeed` override, read raw here; positivity /
    // finiteness is validated in `MeshDescriptor::build`.
    let travel_speed = get_optional_f32_js(obj, "travelSpeed")?;
    // Optional per-state rate policy, read raw; `maxPlaybackRate` and
    // `playbackRate` bounds are validated in `MeshDescriptor::build`.
    let max_playback_rate = get_optional_f32_js(obj, "maxPlaybackRate")?;
    let scale_with_speed = get_optional_bool_js(obj, "scaleWithSpeed")?;
    let playback_rate = get_optional_f32_js(obj, "playbackRate")?;
    let interrupt = if obj.contains_key("interrupt").map_err(js_err)? {
        let raw: JsValue = obj.get("interrupt").map_err(js_err)?;
        if raw.is_null() || raw.is_undefined() {
            None
        } else {
            Some(String::from_js_value_required(raw, "interrupt")?)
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
        glow: glow_from_js(obj, &format!("components.mesh.animations.{name}"))?,
    })
}
