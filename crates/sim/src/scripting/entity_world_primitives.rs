// Entity/world scripting primitive handlers and registration.
// See: context/lib/scripting.md

use postretro_entities::components::spawner::SpawnerComponent;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::{
    ComponentKind, ComponentValue, EntityId, EntityRegistry, ScriptCtx, ScriptError, Transform,
};
use postretro_lighting::script_primitives as light;
use postretro_scripting_core::primitive_adapters::{
    JsonValue, NullableString, WorldQueryFilterInput,
};
use postretro_scripting_core::primitives_registry::{ContextScope, PrimitiveRegistry};

pub(crate) fn register_entity_primitives(registry: &mut PrimitiveRegistry, ctx: ScriptCtx) {
    registry
        .register("entityExists", {
            let ctx = ctx.clone();
            move |id: EntityId| -> Result<bool, ScriptError> { entity_exists(&ctx, id) }
        })
        .scope(ContextScope::Both)
        .doc("Returns true if the entity id refers to a live entity.")
        .param("id", "EntityId")
        .finish();

    registry
        .register("getEntityProperty", {
            let ctx = ctx.clone();
            move |id: EntityId, key: String| -> Result<NullableString, ScriptError> {
                get_entity_property(&ctx, id, &key).map(NullableString)
            }
        })
        .scope(ContextScope::Both)
        .doc("Reads a per-placement KVP value authored on the source `.map` entity. Returns null when the key is absent or the entity has no KVP bag (e.g. runtime-spawned). Available in definition and data contexts.")
        .param("id", "EntityId")
        .param("key", "String")
        .finish();
}

pub(crate) fn entity_exists(ctx: &ScriptCtx, id: EntityId) -> Result<bool, ScriptError> {
    Ok(ctx.registry.borrow().exists(id))
}

pub(crate) fn get_entity_property(
    ctx: &ScriptCtx,
    id: EntityId,
    key: &str,
) -> Result<Option<String>, ScriptError> {
    let reg = ctx.registry.borrow();
    Ok(reg.get_map_kvp(id, key)?)
}

/// Parsed and validated form of the filter passed to `worldQuery`.
enum QueryFilter {
    Light {
        tag: Option<String>,
    },
    Transform {
        tag: Option<String>,
    },
    Emitter {
        tag: Option<String>,
    },
    FogVolume {
        tag: Option<String>,
    },
    EmissiveVolume {
        tag: Option<String>,
    },
    KinematicMover {
        tag: Option<String>,
    },
    TriggerVolume {
        tag: Option<String>,
    },
    Spawner {
        tag: Option<String>,
    },
    Teleporter {
        tag: Option<String>,
    },
    GhostLink {
        tag: Option<String>,
    },
    ProjectileTrap {
        tag: Option<String>,
    },
    AttackPool {
        tag: Option<String>,
    },
    Seam {
        tag: Option<String>,
    },
    /// Always returns an empty array. Sprite visuals are engine-managed.
    AlwaysEmpty,
}

/// Parse the filter object passed to `worldQuery`. Unknown component names
/// surface as `InvalidArgument`.
fn parse_query_filter(component: &str, tag: Option<String>) -> Result<QueryFilter, ScriptError> {
    match component {
        "light" => Ok(QueryFilter::Light { tag }),
        "transform" => Ok(QueryFilter::Transform { tag }),
        "emitter" => Ok(QueryFilter::Emitter { tag }),
        "fog_volume" => Ok(QueryFilter::FogVolume { tag }),
        "emissive_volume" => Ok(QueryFilter::EmissiveVolume { tag }),
        "kinematic_mover" => Ok(QueryFilter::KinematicMover { tag }),
        "trigger_volume" => Ok(QueryFilter::TriggerVolume { tag }),
        "teleporter" => Ok(QueryFilter::Teleporter { tag }),
        "ghost_link" => Ok(QueryFilter::GhostLink { tag }),
        "spawner" => Ok(QueryFilter::Spawner { tag }),
        "projectile_trap" => Ok(QueryFilter::ProjectileTrap { tag }),
        "attack_pool" => Ok(QueryFilter::AttackPool { tag }),
        "seam" => Ok(QueryFilter::Seam { tag }),
        "sprite_visual" => Ok(QueryFilter::AlwaysEmpty),
        other => Err(ScriptError::InvalidArgument {
            reason: format!(
                "worldQuery: unknown component `{other}`; supported: \
                 \"light\" | \"transform\" | \"emitter\" | \"fog_volume\" | \"emissive_volume\" | \"kinematic_mover\" | \"trigger_volume\" | \"teleporter\" | \"ghost_link\" | \"spawner\" | \"projectile_trap\" | \"attack_pool\" | \"seam\" | \"sprite_visual\""
            ),
        }),
    }
}

const WORLD_QUERY_DOC: &str = "Return an array of raw entity snapshots matching the filter. Raises outside a level's data script (module evaluation or `setupLevel`). \
     Returns map-placed instances only; an entity a runtime spawn carries never appears. \
     Filter shape: { component: \"light\" | \"transform\" | \"emitter\" | \"fog_volume\" | \"emissive_volume\" | \"kinematic_mover\" | \"trigger_volume\" | \"teleporter\" | \"ghost_link\" | \"spawner\" | \"projectile_trap\" | \"attack_pool\" | \"seam\" | \"sprite_visual\", tag?: string }. \
     `\"sprite_visual\"` always returns `[]` (engine-managed). \
     Unknown component values raise InvalidArgument. \
     The SDK's `getMapEntities` (`map_entities.ts`) lowers to it and wraps each snapshot in its kind's member handle; the raw primitive is absent from author-facing typedefs.";

const WORLD_GET_GRAVITY_DOC: &str = "Return the level default gravity in m/s² (negative = downward; positive = upward): the gravity outside every gravity volume. \
     Seeded from the worldspawn `initialGravity` KVP at level load and persists until the next level load or a `worldSetGravity` call. \
     Inside a `gravity_volume` the volume's own value holds; this still returns the level default. \
     The SDK wraps this as `getGravity`.";

const WORLD_SET_GRAVITY_DOC: &str = "Set the level default gravity in m/s² (negative = downward; positive = upward): the gravity outside every gravity volume. \
     A `gravity_volume`'s value holds inside it regardless. \
     NaN and non-finite values are ignored with a warning so a misbehaving script cannot wedge particle physics. \
     Effect is immediate and persists until the next level load or another `worldSetGravity` call. \
     The SDK wraps this as `setGravity`.";

/// Collect transform handles as JSON. Every live entity carries `Transform`,
/// so this is effectively an entity query filtered only by tag.
fn collect_transform_handles_json(ctx: &ScriptCtx, tag: Option<&str>) -> serde_json::Value {
    use serde_json::{Map, Value};
    let reg = ctx.registry.borrow();
    let mut arr: Vec<Value> = Vec::new();
    for (id, value) in reg.query_by_component_and_tag(ComponentKind::Transform, tag) {
        if !is_map_placed(&reg, id) {
            continue;
        }
        let ComponentValue::Transform(t) = value else {
            continue;
        };
        let tags = reg.get_tags(id).unwrap_or(&[]).to_vec();
        let mut obj = Map::with_capacity(3);
        obj.insert("id".to_string(), Value::from(id.to_raw()));
        let mut position = Map::with_capacity(3);
        position.insert("x".to_string(), Value::from(t.position.x as f64));
        position.insert("y".to_string(), Value::from(t.position.y as f64));
        position.insert("z".to_string(), Value::from(t.position.z as f64));
        obj.insert("position".to_string(), Value::Object(position));
        obj.insert(
            "tags".to_string(),
            Value::Array(tags.into_iter().map(Value::String).collect()),
        );
        arr.push(Value::Object(obj));
    }
    Value::Array(arr)
}

/// Collect billboard-emitter handles as JSON. `BillboardEmitterComponent` has
/// `#[serde(rename_all = "snake_case")]` so direct serialization gives the wire
/// field names without a manual mapping.
fn collect_emitter_handles_json(ctx: &ScriptCtx, tag: Option<&str>) -> serde_json::Value {
    use serde_json::{Map, Value};
    let reg = ctx.registry.borrow();
    let mut arr: Vec<Value> = Vec::new();
    for (id, value) in reg.query_by_component_and_tag(ComponentKind::BillboardEmitter, tag) {
        if !is_map_placed(&reg, id) {
            continue;
        }
        let ComponentValue::BillboardEmitter(e) = value else {
            continue;
        };
        let tags = reg.get_tags(id).unwrap_or(&[]).to_vec();
        let position = match reg.get_component::<Transform>(id) {
            Ok(t) => {
                let mut p = Map::with_capacity(3);
                p.insert("x".to_string(), Value::from(t.position.x as f64));
                p.insert("y".to_string(), Value::from(t.position.y as f64));
                p.insert("z".to_string(), Value::from(t.position.z as f64));
                Value::Object(p)
            }
            Err(_) => Value::Null,
        };
        let comp = serde_json::to_value(e).expect("BillboardEmitterComponent always serializes");
        let mut obj = Map::with_capacity(4);
        obj.insert("id".to_string(), Value::from(id.to_raw()));
        obj.insert("position".to_string(), position);
        obj.insert(
            "tags".to_string(),
            Value::Array(tags.into_iter().map(Value::String).collect()),
        );
        obj.insert("component".to_string(), comp);
        arr.push(Value::Object(obj));
    }
    Value::Array(arr)
}

/// Collect fog-volume handles as JSON. The component object is hand-rolled via
/// `camel_fields()` rather than serde so the script-facing camelCase keys don't
/// require a wire-affecting `#[serde(rename)]` on the struct.
fn collect_fog_volume_handles_json(ctx: &ScriptCtx, tag: Option<&str>) -> serde_json::Value {
    use serde_json::{Map, Value};
    let reg = ctx.registry.borrow();
    let mut arr: Vec<Value> = Vec::new();
    for (id, value) in reg.query_by_component_and_tag(ComponentKind::FogVolume, tag) {
        if !is_map_placed(&reg, id) {
            continue;
        }
        let ComponentValue::FogVolume(f) = value else {
            continue;
        };
        let tags = reg.get_tags(id).unwrap_or(&[]).to_vec();
        let position = match reg.get_component::<Transform>(id) {
            Ok(t) => {
                let mut p = Map::with_capacity(3);
                p.insert("x".to_string(), Value::from(t.position.x as f64));
                p.insert("y".to_string(), Value::from(t.position.y as f64));
                p.insert("z".to_string(), Value::from(t.position.z as f64));
                Value::Object(p)
            }
            Err(_) => Value::Null,
        };
        let comp = {
            let mut c = Map::with_capacity(7);
            for (key, value) in f.camel_fields() {
                c.insert(key.to_string(), Value::from(value as f64));
            }
            c.insert(
                "tint".to_string(),
                Value::Array(
                    f.tint
                        .iter()
                        .map(|x| Value::from(*x as f64))
                        .collect::<Vec<_>>(),
                ),
            );
            // `animation` crosses through serde so its camelCase wire shape
            // (periodMs, playCount) lands without manual mapping; absent
            // becomes JSON `null` (script-side `null` / Luau `nil`).
            let anim_json = match f.animation.as_ref() {
                Some(anim) => serde_json::to_value(anim).expect("FogAnimation always serializes"),
                None => Value::Null,
            };
            c.insert("animation".to_string(), anim_json);
            Value::Object(c)
        };
        let mut obj = Map::with_capacity(4);
        obj.insert("id".to_string(), Value::from(id.to_raw()));
        obj.insert("position".to_string(), position);
        obj.insert(
            "tags".to_string(),
            Value::Array(tags.into_iter().map(Value::String).collect()),
        );
        obj.insert("component".to_string(), comp);
        arr.push(Value::Object(obj));
    }
    Value::Array(arr)
}

/// Collect emissive-volume member snapshots. The component carries the
/// authored range and the scripted brightness and colour (`{ min, max,
/// brightness, color }`); the animation and its install serial stay engine
/// state. Position is the record origin, the co-op binding point.
fn collect_emissive_volume_handles_json(ctx: &ScriptCtx, tag: Option<&str>) -> serde_json::Value {
    use serde_json::{Map, Value};
    let reg = ctx.registry.borrow();
    let mut arr: Vec<Value> = Vec::new();
    for (id, value) in reg.query_by_component_and_tag(ComponentKind::EmissiveVolume, tag) {
        if !is_map_placed(&reg, id) {
            continue;
        }
        let ComponentValue::EmissiveVolume(volume) = value else {
            continue;
        };
        let tags = reg.get_tags(id).unwrap_or(&[]).to_vec();
        let position = match reg.get_component::<Transform>(id) {
            Ok(t) => {
                let mut p = Map::with_capacity(3);
                p.insert("x".to_string(), Value::from(t.position.x as f64));
                p.insert("y".to_string(), Value::from(t.position.y as f64));
                p.insert("z".to_string(), Value::from(t.position.z as f64));
                Value::Object(p)
            }
            Err(_) => Value::Null,
        };
        let mut component = Map::with_capacity(4);
        component.insert("min".to_string(), Value::from(volume.min as f64));
        component.insert("max".to_string(), Value::from(volume.max as f64));
        component.insert(
            "brightness".to_string(),
            Value::from(volume.brightness as f64),
        );
        component.insert(
            "color".to_string(),
            Value::Array(
                volume
                    .color
                    .iter()
                    .map(|c| Value::from(*c as f64))
                    .collect(),
            ),
        );
        let mut obj = Map::with_capacity(4);
        obj.insert("id".to_string(), Value::from(id.to_raw()));
        obj.insert("position".to_string(), position);
        obj.insert(
            "tags".to_string(),
            Value::Array(tags.into_iter().map(Value::String).collect()),
        );
        obj.insert("component".to_string(), Value::Object(component));
        arr.push(Value::Object(obj));
    }
    Value::Array(arr)
}

/// Collect identity-only member snapshots (`id`, `position`, `tags`) for a map
/// kind whose runtime phase stays engine-owned: kinematic movers (deterministic
/// phase), trigger volumes (arming and activation phase), spawners (fire-time
/// materialization) and projectile traps (host-only schedules). Position
/// reads the entity's Transform. A spawner snapshot also carries
/// `spawnedTags`, the tags each NPC it spawns carries.
fn collect_identity_snapshots_json(
    ctx: &ScriptCtx,
    kind: ComponentKind,
    tag: Option<&str>,
) -> serde_json::Value {
    use serde_json::{Map, Value};

    let reg = ctx.registry.borrow();
    let mut arr = Vec::new();
    for (id, _) in reg.query_by_component_and_tag(kind, tag) {
        if !is_map_placed(&reg, id) {
            continue;
        }
        let tags = reg.get_tags(id).unwrap_or(&[]).to_vec();
        let position = match reg.get_component::<Transform>(id) {
            Ok(t) => {
                let mut p = Map::with_capacity(3);
                p.insert("x".to_string(), Value::from(t.position.x as f64));
                p.insert("y".to_string(), Value::from(t.position.y as f64));
                p.insert("z".to_string(), Value::from(t.position.z as f64));
                Value::Object(p)
            }
            Err(_) => Value::Null,
        };
        let mut obj = Map::with_capacity(3);
        obj.insert("id".to_string(), Value::from(id.to_raw()));
        obj.insert("position".to_string(), position);
        obj.insert(
            "tags".to_string(),
            Value::Array(tags.into_iter().map(Value::String).collect()),
        );
        if kind == ComponentKind::Spawner {
            let spawned_tags = reg
                .get_component::<SpawnerComponent>(id)
                .map(|spawner| spawner.spawned_tags.clone())
                .unwrap_or_default();
            obj.insert(
                "spawnedTags".to_string(),
                Value::Array(spawned_tags.into_iter().map(Value::String).collect()),
            );
        }
        arr.push(Value::Object(obj));
    }
    Value::Array(arr)
}

/// `worldQuery` returns map-placed instances only: map placement, or no
/// descriptor provenance at all (built-in map kinds such as trigger volumes,
/// spawners and FGD lights carry none). A light or emitter carried by a
/// runtime-spawned NPC — or by a player pawn — never appears, so a member set
/// is fixed at install.
fn is_map_placed(reg: &EntityRegistry, id: EntityId) -> bool {
    reg.get_component::<DescriptorProvenance>(id)
        .map_or(true, |provenance| {
            provenance.spawn_path == DescriptorSpawnPath::MapPlacement
        })
}

/// Map members exist only once a level is installed, so the map-member query
/// raises outside a level's data script (module evaluation or `setupLevel`) —
/// in a mod start script, mod init, or the definition context — naming the
/// author-facing call. The message names `getMapEntities` (the SDK spelling)
/// and the raw `worldQuery` primitive.
/// See: context/lib/scripting.md §12 (Entity addressing).
fn require_level_data_context() -> Result<(), ScriptError> {
    if postretro_scripting_core::level_data_context::in_level_data_context() {
        return Ok(());
    }
    Err(ScriptError::InvalidArgument {
        reason: "getMapEntities (worldQuery) is available only during a level data script's \
                 module evaluation or `setupLevel`; no level's map entities exist in a mod \
                 start script or mod init"
            .to_string(),
    })
}

/// Register the world-domain primitives: `worldQuery`, `worldGetGravity`, and
/// `worldSetGravity`. All three install in both definition and data contexts;
/// `worldQuery` itself raises outside a level data context
/// (`require_level_data_context`).
pub(crate) fn register_world_primitives(registry: &mut PrimitiveRegistry, ctx: ScriptCtx) {
    register_world_query(registry, ctx.clone());
    register_world_gravity(registry, ctx);
}

// Lives in world.rs because it dispatches across all component domains; per-domain helpers stay in their sibling primitive modules.
fn register_world_query(registry: &mut PrimitiveRegistry, ctx: ScriptCtx) {
    registry
        .register("worldQuery", {
            let ctx = ctx.clone();
            move |filter: WorldQueryFilterInput| -> Result<JsonValue, ScriptError> {
                require_level_data_context()?;
                let filter = parse_query_filter(&filter.component, filter.tag)?;
                match filter {
                    QueryFilter::Light { tag } => {
                        let mut handles = light::collect_light_handles(&ctx, tag.as_deref());
                        {
                            let reg = ctx.registry.borrow();
                            handles.retain(|handle| is_map_placed(&reg, handle.id()));
                        }
                        Ok(JsonValue(light::handles_to_json(handles)))
                    }
                    QueryFilter::Transform { tag } => Ok(JsonValue(
                        collect_transform_handles_json(&ctx, tag.as_deref()),
                    )),
                    QueryFilter::Emitter { tag } => Ok(JsonValue(collect_emitter_handles_json(
                        &ctx,
                        tag.as_deref(),
                    ))),
                    QueryFilter::FogVolume { tag } => Ok(JsonValue(
                        collect_fog_volume_handles_json(&ctx, tag.as_deref()),
                    )),
                    QueryFilter::EmissiveVolume { tag } => Ok(JsonValue(
                        collect_emissive_volume_handles_json(&ctx, tag.as_deref()),
                    )),
                    QueryFilter::KinematicMover { tag } => {
                        Ok(JsonValue(collect_identity_snapshots_json(
                            &ctx,
                            ComponentKind::KinematicMover,
                            tag.as_deref(),
                        )))
                    }
                    QueryFilter::Teleporter { tag } => {
                        Ok(JsonValue(collect_identity_snapshots_json(
                            &ctx,
                            ComponentKind::Teleporter,
                            tag.as_deref(),
                        )))
                    }
                    QueryFilter::GhostLink { tag } => {
                        Ok(JsonValue(collect_identity_snapshots_json(
                            &ctx,
                            ComponentKind::GhostLink,
                            tag.as_deref(),
                        )))
                    }
                    QueryFilter::TriggerVolume { tag } => {
                        Ok(JsonValue(collect_identity_snapshots_json(
                            &ctx,
                            ComponentKind::TriggerVolume,
                            tag.as_deref(),
                        )))
                    }
                    QueryFilter::Spawner { tag } => Ok(JsonValue(collect_identity_snapshots_json(
                        &ctx,
                        ComponentKind::Spawner,
                        tag.as_deref(),
                    ))),
                    QueryFilter::ProjectileTrap { tag } => {
                        Ok(JsonValue(collect_identity_snapshots_json(
                            &ctx,
                            ComponentKind::ProjectileTrap,
                            tag.as_deref(),
                        )))
                    }
                    QueryFilter::AttackPool { tag } => {
                        Ok(JsonValue(collect_identity_snapshots_json(
                            &ctx,
                            ComponentKind::AttackPool,
                            tag.as_deref(),
                        )))
                    }
                    QueryFilter::Seam { tag } => Ok(JsonValue(collect_identity_snapshots_json(
                        &ctx,
                        ComponentKind::Seam,
                        tag.as_deref(),
                    ))),
                    QueryFilter::AlwaysEmpty => Ok(JsonValue(serde_json::Value::Array(Vec::new()))),
                }
            }
        })
        .scope(ContextScope::Both)
        .doc(WORLD_QUERY_DOC)
        .param("filter", "WorldQueryFilter")
        .finish();
}

fn register_world_gravity(registry: &mut PrimitiveRegistry, ctx: ScriptCtx) {
    // worldGetGravity ------------------------------------------------------
    registry
        .register("worldGetGravity", {
            let ctx = ctx.clone();
            move || -> Result<f32, ScriptError> { Ok(ctx.gravity.get()) }
        })
        .scope(ContextScope::Both)
        .doc(WORLD_GET_GRAVITY_DOC)
        .finish();

    // worldSetGravity ------------------------------------------------------
    registry
        .register("worldSetGravity", {
            move |value: f32| -> Result<(), ScriptError> {
                if !value.is_finite() {
                    log::warn!("[Scripting] setGravity: rejected non-finite value");
                    return Ok(());
                }
                ctx.gravity.set(value);
                Ok(())
            }
        })
        .scope(ContextScope::Both)
        .doc(WORLD_SET_GRAVITY_DOC)
        .param("value", "f32")
        .finish();
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use postretro_entities::components::light::{FalloffKind, LightComponent, LightKind};
    use postretro_entities::{
        KinematicMoverComponent, KinematicMoverMode, NamedReaction, PrimitiveDescriptor,
        ReactionDescriptor, SequenceStep, TriggerActivation, TriggerCommand, TriggerFireMode,
        TriggerVolumeComponent, VolumeTriggerEventDescriptor,
    };
    use postretro_level_format::data_script::DataScriptSection;
    use postretro_scripting_core::level_data_context::LevelDataContext;
    use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
    use postretro_scripting_core::runtime::{ScriptRuntime, ScriptRuntimeConfig};
    use serde_json::json;
    use std::path::{Path, PathBuf};

    fn registry_with_gravity() -> (PrimitiveRegistry, ScriptCtx) {
        let ctx = ScriptCtx::new();
        let mut r = PrimitiveRegistry::new();
        register_world_gravity(&mut r, ctx.clone());
        (r, ctx)
    }

    fn test_ctx_with_light(is_dynamic: bool, tag: Option<&str>) -> (ScriptCtx, EntityId) {
        let ctx = ScriptCtx::new();
        let id;
        {
            let mut reg = ctx.registry.borrow_mut();
            id = reg.spawn(Transform::default());
            reg.set_component(
                id,
                LightComponent {
                    origin: [1.0, 2.0, 3.0],
                    light_type: LightKind::Point,
                    intensity: 1.0,
                    color: [1.0, 1.0, 1.0],
                    falloff_model: FalloffKind::InverseSquared,
                    falloff_range: 10.0,
                    cone_angle_inner: None,
                    cone_angle_outer: None,
                    cone_direction: None,
                    is_dynamic,
                    animated_slot: None,
                    follow_transform: false,
                    carrier: None,
                    animation: None,
                },
            )
            .unwrap();
            if let Some(t) = tag {
                reg.set_tags(id, vec![t.to_string()]).unwrap();
            }
        }
        (ctx, id)
    }

    fn add_mover(ctx: &ScriptCtx, tag: Option<&str>) -> EntityId {
        let mut reg = ctx.registry.borrow_mut();
        let id = reg.spawn(Transform {
            position: Vec3::new(4.0, 5.0, 6.0),
            ..Transform::default()
        });
        reg.set_component(
            id,
            KinematicMoverComponent::new(
                9,
                postretro_entities::KinematicMoverConfig {
                    waypoints: vec![Vec3::ZERO, Vec3::X],
                    waypoint_names: vec!["start".to_string(), "end".to_string()],
                    speed_mps: 1.0,
                    wait_ms: 0.0,
                    mode: KinematicMoverMode::PingPong,
                    started: false,
                    spin_axis: Vec3::ZERO,
                    initial_spin_rate_rad_s: 0.0,
                    spin_accel_rad_s2: 0.0,
                    carry_yaw: false,
                },
            ),
        )
        .unwrap();
        if let Some(tag) = tag {
            reg.set_tags(id, vec![tag.to_string()]).unwrap();
        }
        id
    }

    fn add_trigger(ctx: &ScriptCtx, tag: Option<&str>) -> EntityId {
        let mut reg = ctx.registry.borrow_mut();
        let id = reg.spawn(Transform {
            position: Vec3::new(7.0, 8.0, 9.0),
            ..Transform::default()
        });
        reg.set_component(
            id,
            TriggerVolumeComponent::new(
                TriggerActivation::Touch,
                "lift".to_string(),
                "open_lift".to_string(),
                "close_lift".to_string(),
                TriggerCommand::Start,
                TriggerFireMode::Multiple,
                0.0,
                false,
            ),
        )
        .unwrap();
        if let Some(tag) = tag {
            reg.set_tags(id, vec![tag.to_string()]).unwrap();
        }
        id
    }

    fn install_all(registry: &PrimitiveRegistry, qjs: &rquickjs::Ctx<'_>) {
        for p in registry.iter() {
            (p.quickjs_installer)(qjs).unwrap();
        }
    }

    fn install_all_lua(registry: &PrimitiveRegistry, lua: &mlua::Lua) {
        for p in registry.iter() {
            (p.luau_installer)(lua).unwrap();
        }
    }

    fn registry_for(ctx: ScriptCtx) -> PrimitiveRegistry {
        let mut r = PrimitiveRegistry::new();
        postretro_lighting::script_primitives::register_light_entity_primitives(
            &mut r,
            ctx.clone(),
        );
        register_world_primitives(&mut r, ctx);
        r
    }

    fn dev_script_fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join("content/dev/scripts")
            .join(name)
    }

    fn expected_trigger_fanout_reactions(trigger: EntityId) -> Vec<NamedReaction> {
        let by_tag = |name: &str, primitive: &str| NamedReaction {
            name: name.to_string(),
            unnamed: false,
            descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                primitive: primitive.to_string(),
                target: None,
                kind: None,
                tag: Some("fixture_tripwire".to_string()),
                on_complete: None,
                args: json!({}),
            }),
        };
        let by_id = |name: &str, primitive: &str| NamedReaction {
            name: format!("{name}.{}", trigger.to_raw()),
            unnamed: false,
            descriptor: ReactionDescriptor::Sequence(vec![SequenceStep {
                id: trigger.into(),
                primitive: primitive.to_string(),
                args: json!({}),
            }]),
        };

        vec![
            by_tag("trigger.fixture.armByTag", "armTrigger"),
            by_tag("trigger.fixture.disarmByTag", "disarmTrigger"),
            by_id("trigger.fixture.armById", "armTrigger"),
            by_id("trigger.fixture.disarmById", "disarmTrigger"),
        ]
    }

    #[test]
    fn world_query_reachable_from_quickjs_returns_handle_array() {
        let _level = LevelDataContext::enter();
        let (ctx, id) = test_ctx_with_light(true, Some("foo"));
        let r = registry_for(ctx);
        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        jsctx.with(|qjs| {
            install_all(&r, &qjs);
            let script = r#"
                const hs = worldQuery({ component: "light", tag: "foo" });
                JSON.stringify(hs.map(h => ({
                    id: h.id,
                    x: h.position.x,
                    tags: h.tags,
                    dyn: h.isDynamic,
                })))
            "#;
            let got: String = qjs.eval(script).unwrap();
            let expected = format!(
                r#"[{{"id":{},"x":1,"tags":["foo"],"dyn":true}}]"#,
                id.to_raw()
            );
            assert_eq!(got, expected);
        });
    }

    #[test]
    fn world_query_reachable_from_luau_returns_handle_table() {
        let _level = LevelDataContext::enter();
        let (ctx, _id) = test_ctx_with_light(true, None);
        let r = registry_for(ctx);
        let lua = mlua::Lua::new();
        install_all_lua(&r, &lua);
        let count: i64 = lua
            .load(
                r#"
                local hs = worldQuery({ component = "light" })
                return #hs
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn world_query_light_component_returns_light_handles() {
        let _level = LevelDataContext::enter();
        let (ctx, id) = test_ctx_with_light(true, Some("hallway_wave"));
        let r = registry_for(ctx);
        let raw = id.to_raw();

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        jsctx.with(|qjs| {
            install_all(&r, &qjs);
            let json: String = qjs
                .eval(
                    r#"
                    const hs = worldQuery({ component: "light", tag: "hallway_wave" });
                    JSON.stringify(hs.map(h => ({
                        id: h.id,
                        isDynamic: h.isDynamic,
                        tags: h.tags,
                        x: h.position.x,
                        y: h.position.y,
                        z: h.position.z,
                    })))
                    "#,
                )
                .unwrap();
            let expected = format!(
                r#"[{{"id":{raw},"isDynamic":true,"tags":["hallway_wave"],"x":1,"y":2,"z":3}}]"#
            );
            assert_eq!(json, expected);
        });

        let lua = mlua::Lua::new();
        install_all_lua(&r, &lua);
        let (got_id, is_dynamic, first_tag, x, y, z): (i64, bool, String, f64, f64, f64) = lua
            .load(
                r#"
                local hs = worldQuery({ component = "light", tag = "hallway_wave" })
                local h = hs[1]
                return h.id, h.isDynamic, h.tags[1], h.position.x,
                       h.position.y, h.position.z
                "#,
            )
            .eval()
            .unwrap();
        assert_eq!(got_id as u32, raw);
        assert!(is_dynamic);
        assert_eq!(first_tag, "hallway_wave");
        assert!((x - 1.0).abs() < 1e-5);
        assert!((y - 2.0).abs() < 1e-5);
        assert!((z - 3.0).abs() < 1e-5);
    }

    #[test]
    fn world_query_kinematic_mover_returns_tagged_mover_snapshots() {
        let _level = LevelDataContext::enter();
        let (ctx, _) = test_ctx_with_light(true, Some("not_a_mover"));
        let id = add_mover(&ctx, Some("bridge-lift"));
        let r = registry_for(ctx);
        let raw = id.to_raw();

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        jsctx.with(|qjs| {
            install_all(&r, &qjs);
            let json: String = qjs
                .eval(
                    r#"
                    const hs = worldQuery({ component: "kinematic_mover", tag: "bridge-lift" });
                    JSON.stringify(hs)
                    "#,
                )
                .unwrap();
            assert_eq!(
                json,
                format!(
                    r#"[{{"id":{raw},"position":{{"x":4,"y":5,"z":6}},"tags":["bridge-lift"]}}]"#
                )
            );
        });

        let lua = mlua::Lua::new();
        install_all_lua(&r, &lua);
        let (count, returned_id, tag): (i64, i64, String) = lua
            .load(
                r#"
                local hs = worldQuery({ component = "kinematic_mover", tag = "bridge-lift" })
                return #hs, hs[1].id, hs[1].tags[1]
                "#,
            )
            .eval()
            .unwrap();
        assert_eq!(count, 1);
        assert_eq!(returned_id as u32, raw);
        assert_eq!(tag, "bridge-lift");
    }

    #[test]
    fn world_query_trigger_volume_returns_identity_snapshot_without_runtime_state() {
        let _level = LevelDataContext::enter();
        let (ctx, _) = test_ctx_with_light(true, Some("not_a_trigger"));
        let id = add_trigger(&ctx, Some("tripwire"));
        let r = registry_for(ctx);
        let raw = id.to_raw();

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        jsctx.with(|qjs| {
            install_all(&r, &qjs);
            let json: String = qjs
                .eval(
                    r#"
                    const hs = worldQuery({ component: "trigger_volume", tag: "tripwire" });
                    JSON.stringify(hs)
                    "#,
                )
                .unwrap();
            assert_eq!(
                json,
                format!(r#"[{{"id":{raw},"position":{{"x":7,"y":8,"z":9}},"tags":["tripwire"]}}]"#)
            );
        });

        let lua = mlua::Lua::new();
        install_all_lua(&r, &lua);
        let (count, returned_id, tag, x, y, z): (i64, i64, String, f64, f64, f64) = lua
            .load(
                r#"
                local hs = worldQuery({ component = "trigger_volume", tag = "tripwire" })
                local h = hs[1]
                return #hs, h.id, h.tags[1], h.position.x, h.position.y, h.position.z
                "#,
            )
            .eval()
            .unwrap();
        assert_eq!(count, 1);
        assert_eq!(returned_id as u32, raw);
        assert_eq!(tag, "tripwire");
        assert_eq!((x, y, z), (7.0, 8.0, 9.0));
    }

    #[test]
    fn trigger_members_build_arm_and_disarm_steps_in_both_runtimes() {
        let _level = LevelDataContext::enter();
        let (ctx, _) = test_ctx_with_light(true, Some("not_a_trigger"));
        let id = add_trigger(&ctx, Some("tripwire"));
        let r = registry_for(ctx);
        let raw = id.to_raw();

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        jsctx.with(|qjs| {
            install_all(&r, &qjs);
            postretro_scripting_core::quickjs::evaluate_prelude(&qjs).unwrap();
            let json: String = qjs
                .eval(
                    r#"
                    const h = getMapEntities("trigger", { tag: "tripwire" })[0];
                    JSON.stringify({
                      id: h.id,
                      tags: h.tags,
                      arm: h.arm(),
                      disarm: h.disarm(),
                      exposesArmed: Object.hasOwn(h, "armed"),
                    })
                    "#,
                )
                .unwrap();
            assert_eq!(
                json,
                format!(
                    r#"{{"id":{raw},"tags":["tripwire"],"arm":[{{"id":{raw},"primitive":"armTrigger","args":{{}}}}],"disarm":[{{"id":{raw},"primitive":"disarmTrigger","args":{{}}}}],"exposesArmed":false}}"#
                )
            );
        });

        let lua = mlua::Lua::new();
        install_all_lua(&r, &lua);
        postretro_scripting_core::luau_prelude::evaluate_prelude(&lua, None).unwrap();
        let (returned_id, arm_primitive, disarm_primitive, exposes_armed, bridge_hidden): (
            i64,
            String,
            String,
            bool,
            bool,
        ) = lua
            .load(
                r#"
                local h = getMapEntities("trigger", { tag = "tripwire" })[1]
                return h.id, h:arm()[1].primitive, h:disarm()[1].primitive,
                    h.armed ~= nil, wrapTriggerVolumeEntity == nil
                "#,
            )
            .eval()
            .unwrap();
        assert_eq!(returned_id as u32, raw);
        assert_eq!(arm_primitive, "armTrigger");
        assert_eq!(disarm_primitive, "disarmTrigger");
        assert!(!exposes_armed);
        assert!(bridge_hidden);
    }

    #[test]
    fn trigger_fanout_authoring_fixtures_produce_identical_closed_arm_disarm_reactions() {
        // Regression: the shipped fixtures must traverse the production TS bundler
        // and per-level VM paths, not merely remain unreferenced review examples.
        let ctx = ScriptCtx::new();
        let trigger = add_trigger(&ctx, Some("fixture_tripwire"));
        let primitives = registry_for(ctx.clone());
        let runtime = ScriptRuntime::new(&primitives, &ScriptRuntimeConfig::default(), &ctx)
            .expect("fixture runtime constructs");
        let ts_fixture = dev_script_fixture("trigger-fanout-fixture.ts");
        let luau_fixture = dev_script_fixture("trigger-fanout-fixture.luau");
        let fixture_root = ts_fixture.parent().expect("fixture has a parent");

        // `bundle_entry` is the library implementation behind `scripts-build`.
        // The data runtime receives the resulting bytes exactly as a PRL section does.
        let ts_section = DataScriptSection {
            compiled_bytes: postretro_script_compiler::bundle_entry(&ts_fixture)
                .expect("TypeScript fixture bundles through scripts-build")
                .into_bytes(),
            source_path: ts_fixture.to_string_lossy().into_owned(),
        };
        let luau_section = DataScriptSection {
            compiled_bytes: std::fs::read(&luau_fixture).expect("Luau fixture reads"),
            source_path: luau_fixture.to_string_lossy().into_owned(),
        };

        let ts = runtime.run_data_script(&ts_section, fixture_root);
        let luau = runtime.run_data_script(&luau_section, fixture_root);
        let expected = expected_trigger_fanout_reactions(trigger);

        assert_eq!(
            ts.reactions, expected,
            "TS fixture queries the real trigger snapshot"
        );
        assert_eq!(
            luau.reactions, expected,
            "Luau fixture queries the real trigger snapshot"
        );
        assert_eq!(
            ts, luau,
            "both authoring runtimes register the same trigger control contract"
        );
    }

    // Map members exist only inside a level, so the map-member query
    // (`getMapEntities`, lowered to the raw `worldQuery` primitive) raises
    // naming the call in a mod start script, and the same call succeeds in
    // `setupLevel` — in both runtimes.
    #[test]
    fn get_map_entities_raises_in_a_mod_start_script_and_succeeds_in_setup_level() {
        let ctx = ScriptCtx::new();
        let plate = add_trigger(&ctx, Some("plate"));
        let primitives = registry_for(ctx.clone());

        for (file, source) in [
            (
                "start-script.js",
                r#"worldQuery({ component: "trigger_volume", tag: "plate" });
                   globalThis.__postretroModManifest = { name: "m", id: "m", version: "1" };"#,
            ),
            (
                "start-script.luau",
                r#"worldQuery({ component = "trigger_volume", tag = "plate" })
                   return { name = "m", id = "m", version = "1" }"#,
            ),
        ] {
            let mod_root = tempfile::tempdir().expect("mod root");
            std::fs::write(mod_root.path().join(file), source).expect("start script writes");
            let mut runtime =
                ScriptRuntime::new(&primitives, &ScriptRuntimeConfig::default(), &ctx)
                    .expect("runtime constructs");
            let error = runtime
                .run_mod_init(mod_root.path())
                .expect_err("a start script has no level to query");
            assert!(
                error.to_string().contains("getMapEntities"),
                "{file}: the error names the call: {error}"
            );
        }

        let runtime = ScriptRuntime::new(&primitives, &ScriptRuntimeConfig::default(), &ctx)
            .expect("runtime constructs");
        let level_root = tempfile::tempdir().expect("level root");
        for (file, source) in [
            (
                "level.js",
                r#"function setupLevel() {
                       const plates = worldQuery({ component: "trigger_volume", tag: "plate" });
                       return { reactions: [{ name: "seen", sequence: plates.map(
                           (t) => ({ id: t.id, primitive: "armTrigger", args: {} })) }] };
                   }"#,
            ),
            (
                "level.luau",
                r#"function setupLevel()
                       local plates = worldQuery({ component = "trigger_volume", tag = "plate" })
                       return { reactions = { { name = "seen", sequence = {
                           { id = plates[1].id, primitive = "armTrigger", args = {} } } } } }
                   end"#,
            ),
        ] {
            let path = level_root.path().join(file);
            let section = DataScriptSection {
                compiled_bytes: source.as_bytes().to_vec(),
                source_path: path.to_string_lossy().into_owned(),
            };
            let manifest = runtime.run_data_script(&section, level_root.path());
            assert_eq!(
                manifest.reactions,
                vec![NamedReaction {
                    name: "seen".into(),
                    unnamed: false,
                    descriptor: ReactionDescriptor::Sequence(vec![SequenceStep {
                        id: plate.into(),
                        primitive: "armTrigger".into(),
                        args: json!({}),
                    }]),
                }],
                "{file}: setupLevel queries the installed trigger member"
            );
        }
        assert!(
            !postretro_scripting_core::level_data_context::in_level_data_context(),
            "the data context ends with the data script"
        );
    }

    // The presser fixture binds each `fixture_presser` volume through its own
    // trigger member's `on`: one volume-keyed entry per volume, never a
    // tag-keyed rule. Its reactions address the fire's subjects through the
    // `on.activators` / `on.trigger` tokens.
    #[test]
    fn trigger_event_presser_fixtures_produce_identical_wire_in_both_runtimes() {
        let ctx = ScriptCtx::new();
        let first_plate = add_trigger(&ctx, Some("fixture_presser"));
        let second_plate = add_trigger(&ctx, Some("fixture_presser"));
        add_trigger(&ctx, Some("unrelated_plate"));
        let primitives = registry_for(ctx.clone());
        let runtime = ScriptRuntime::new(&primitives, &ScriptRuntimeConfig::default(), &ctx)
            .expect("fixture runtime constructs");
        let ts_fixture = dev_script_fixture("trigger-event-presser-fixture.ts");
        let luau_fixture = dev_script_fixture("trigger-event-presser-fixture.luau");
        let fixture_root = ts_fixture.parent().expect("fixture has a parent");
        let ts_section = DataScriptSection {
            compiled_bytes: postretro_script_compiler::bundle_entry(&ts_fixture)
                .expect("TypeScript presser fixture bundles through scripts-build")
                .into_bytes(),
            source_path: ts_fixture.to_string_lossy().into_owned(),
        };
        let luau_section = DataScriptSection {
            compiled_bytes: std::fs::read(&luau_fixture).expect("Luau fixture reads"),
            source_path: luau_fixture.to_string_lossy().into_owned(),
        };

        let ts = runtime.run_data_script(&ts_section, fixture_root);
        let luau = runtime.run_data_script(&luau_section, fixture_root);

        assert_eq!(
            ts, luau,
            "TS and Luau must emit byte-equivalent descriptor data"
        );
        let fire = vec![
            "fixture.presser.damage".to_string(),
            "fixture.presser.disarm".to_string(),
        ];
        assert_eq!(
            ts.trigger_events,
            vec![
                VolumeTriggerEventDescriptor {
                    trigger: first_plate,
                    event: "enter".to_string(),
                    fire: fire.clone(),
                },
                VolumeTriggerEventDescriptor {
                    trigger: second_plate,
                    event: "enter".to_string(),
                    fire,
                },
            ],
            "each presser volume binds through its own member, keyed by volume"
        );
        assert_eq!(
            ts.reactions,
            vec![
                NamedReaction {
                    name: "fixture.presser.damage".into(),
                    unnamed: false,
                    descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                        primitive: "applyDamage".into(),
                        target: Some("@activators".into()),
                        kind: None,
                        tag: None,
                        on_complete: None,
                        args: json!({ "amount": 25 }),
                    }),
                },
                NamedReaction {
                    name: "fixture.presser.disarm".into(),
                    unnamed: false,
                    descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                        primitive: "disarmTrigger".into(),
                        target: Some("@trigger".into()),
                        kind: None,
                        tag: None,
                        on_complete: None,
                        args: json!({}),
                    }),
                },
            ],
            "`on.activators.damage` and `on.trigger.disarm` lower to subject-token bodies"
        );
    }

    #[test]
    fn world_query_handle_component_exposes_camel_case_keys() {
        let _level = LevelDataContext::enter();
        // Regression: if `LightComponent`'s serde shape ever reverts to snake_case,
        // scripts silently see `undefined`/`nil` for `lightType`, `falloffModel`, etc.
        let (ctx, id) = test_ctx_with_light(true, Some("alpha"));
        {
            let mut registry = ctx.registry.borrow_mut();
            let mut component = registry
                .get_component::<LightComponent>(id)
                .expect("fixture light exists")
                .clone();
            component.animated_slot = Some(5);
            registry
                .set_component(id, component)
                .expect("fixture light updates");
        }
        let r = registry_for(ctx);

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        jsctx.with(|qjs| {
            install_all(&r, &qjs);
            let json: String = qjs
                .eval(
                    r#"
                    const hs = worldQuery({ component: "light", tag: "alpha" });
                    const c = hs[0].component;
                    JSON.stringify({
                        lightType: c.lightType,
                        falloffModel: c.falloffModel,
                        falloffRange: c.falloffRange,
                        isDynamic: c.isDynamic,
                        exposesAnimatedSlot: Object.hasOwn(c, "animatedSlot"),
                    })
                    "#,
                )
                .unwrap();
            assert_eq!(
                json,
                r#"{"lightType":"Point","falloffModel":"InverseSquared","falloffRange":10,"isDynamic":true,"exposesAnimatedSlot":false}"#
            );
        });

        let lua = mlua::Lua::new();
        install_all_lua(&r, &lua);
        let (light_type, falloff_model, falloff_range, is_dynamic, exposes_animated_slot): (
            String,
            String,
            f64,
            bool,
            bool,
        ) = lua
            .load(
                r#"
                local hs = worldQuery({ component = "light", tag = "alpha" })
                local c = hs[1].component
                return c.lightType, c.falloffModel, c.falloffRange, c.isDynamic,
                    c.animatedSlot ~= nil
                "#,
            )
            .eval()
            .unwrap();
        assert_eq!(light_type, "Point");
        assert_eq!(falloff_model, "InverseSquared");
        assert!((falloff_range - 10.0).abs() < 1e-5);
        assert!(is_dynamic);
        assert!(!exposes_animated_slot);
    }

    #[test]
    fn world_query_unknown_and_removed_particle_components_error() {
        let _level = LevelDataContext::enter();
        let (ctx, _id) = test_ctx_with_light(true, None);
        let r = registry_for(ctx);

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        for component in ["decal", "particle_state", "particle"] {
            jsctx.with(|qjs| {
                install_all(&r, &qjs);
                qjs.globals().set("removedComponent", component).unwrap();
                let msg: String = qjs
                    .eval::<String, _>(
                        r#"try { worldQuery({ component: removedComponent }); "no-throw" }
                       catch (e) { String(e.message || e) }"#,
                    )
                    .unwrap();
                assert!(
                    msg.contains("invalid argument")
                        && msg.contains("unknown component")
                        && msg.contains(component),
                    "expected InvalidArgument from QuickJS, got: {msg}"
                );
            });

            let lua = mlua::Lua::new();
            install_all_lua(&r, &lua);
            lua.globals().set("removedComponent", component).unwrap();
            let (ok, err): (bool, String) = lua
                .load(
                    r#"
                local ok, err = pcall(function()
                    return worldQuery({ component = removedComponent })
                end)
                return ok, tostring(err)
                "#,
                )
                .eval()
                .unwrap();
            assert!(!ok, "expected Luau call to error");
            assert!(
                err.contains("invalid argument")
                    && err.contains("unknown component")
                    && err.contains(component),
                "expected InvalidArgument from Luau, got: {err}"
            );
        }
    }

    #[test]
    fn world_query_tag_filter_excludes_unmatched() {
        let _level = LevelDataContext::enter();
        let (ctx, first) = test_ctx_with_light(true, Some("alpha"));
        let second;
        {
            let mut reg = ctx.registry.borrow_mut();
            second = reg.spawn(Transform::default());
            reg.set_component(
                second,
                LightComponent {
                    origin: [9.0, 9.0, 9.0],
                    light_type: LightKind::Point,
                    intensity: 1.0,
                    color: [1.0, 1.0, 1.0],
                    falloff_model: FalloffKind::InverseSquared,
                    falloff_range: 10.0,
                    cone_angle_inner: None,
                    cone_angle_outer: None,
                    cone_direction: None,
                    is_dynamic: true,
                    animated_slot: None,
                    follow_transform: false,
                    carrier: None,
                    animation: None,
                },
            )
            .unwrap();
            reg.set_tags(second, vec!["beta".to_string()]).unwrap();
        }
        let r = registry_for(ctx);
        let first_raw = first.to_raw();

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        jsctx.with(|qjs| {
            install_all(&r, &qjs);
            let filtered: String = qjs
                .eval(
                    r#"
                    const hs = worldQuery({ component: "light", tag: "alpha" });
                    JSON.stringify(hs.map(h => h.id))
                    "#,
                )
                .unwrap();
            assert_eq!(filtered, format!("[{first_raw}]"));
            let total: i32 = qjs
                .eval(r#"worldQuery({ component: "light" }).length"#)
                .unwrap();
            assert_eq!(total, 2);
        });

        let lua = mlua::Lua::new();
        install_all_lua(&r, &lua);
        let (filtered_count, filtered_id, total_count): (i64, i64, i64) = lua
            .load(
                r#"
                local hs = worldQuery({ component = "light", tag = "alpha" })
                local all = worldQuery({ component = "light" })
                return #hs, hs[1].id, #all
                "#,
            )
            .eval()
            .unwrap();
        assert_eq!(filtered_count, 1);
        assert_eq!(filtered_id as u32, first_raw);
        assert_eq!(total_count, 2);
    }

    #[test]
    fn world_query_returns_both_tags_for_multi_tagged_entity() {
        let _level = LevelDataContext::enter();
        // Regression: after `Option<String>` -> `Vec<String>` migration, a query
        // matching one tag must still surface all tags on the JS-facing handle.
        let (ctx, id) = test_ctx_with_light(true, None);
        {
            let mut reg = ctx.registry.borrow_mut();
            reg.set_tags(id, vec!["a".into(), "b".into()]).unwrap();
        }
        let r = registry_for(ctx);
        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        jsctx.with(|qjs| {
            install_all(&r, &qjs);
            let json: String = qjs
                .eval(
                    r#"
                    const hs = worldQuery({ component: "light", tag: "a" });
                    JSON.stringify(hs.map(h => ({ id: h.id, tags: h.tags })))
                    "#,
                )
                .unwrap();
            assert!(
                json.contains(r#""tags":["a","b"]"#),
                "expected handle JSON to contain both tags, got: {json}"
            );
        });
    }

    #[test]
    fn world_query_tag_wrong_type_errors() {
        // Regression: numeric `tag` previously fell through `Option::ok()` and returned all lights.
        let (ctx, _id) = test_ctx_with_light(true, Some("alpha"));
        let r = registry_for(ctx);

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        jsctx.with(|qjs| {
            install_all(&r, &qjs);
            let result: String = qjs
                .eval::<String, _>(
                    r#"try { worldQuery({ component: "light", tag: 42 }); "no-throw" }
                       catch (e) { "threw" }"#,
                )
                .unwrap();
            assert_eq!(
                result, "threw",
                "QuickJS world_query with numeric tag must throw, not silently return all lights"
            );
        });

        // Luau: mlua coerces numbers to strings, so tag=42 becomes "42". Either
        // erroring or matching no entity is acceptable; it must not return all lights.
        let lua = mlua::Lua::new();
        install_all_lua(&r, &lua);
        let count: i64 = lua
            .load(
                r#"
                local ok, val = pcall(function()
                    return worldQuery({ component = "light", tag = 42 })
                end)
                if ok then
                    return #val
                else
                    return -1
                end
                "#,
            )
            .eval()
            .unwrap();
        assert_ne!(
            count, 1,
            "Luau world_query with numeric tag must not silently return the tagged light \
             as if no filter were applied"
        );
        assert!(count == 0 || count == -1, "got unexpected count: {count}");
    }

    #[test]
    fn primitive_context_scopes() {
        let ctx = ScriptCtx::new();
        let r = registry_for(ctx);
        let scope_of = |name: &str| {
            r.iter()
                .find(|p| p.name == name)
                .map(|p| p.context_scope)
                .unwrap_or_else(|| panic!("primitive {name} not found"))
        };
        assert_eq!(scope_of("worldQuery"), ContextScope::Both);
        assert_eq!(scope_of("setLightAnimation"), ContextScope::DefinitionOnly);
    }

    #[test]
    fn get_gravity_reflects_seeded_value_from_quickjs() {
        let (r, ctx) = registry_with_gravity();
        ctx.gravity.set(-7.5);

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        jsctx.with(|jsctx| {
            for p in r.iter() {
                (p.quickjs_installer)(&jsctx).unwrap();
            }
            let got: f64 = jsctx.eval("worldGetGravity()").unwrap();
            assert!((got - -7.5).abs() < 1e-5, "got {got}");
        });
    }

    #[test]
    fn set_gravity_updates_value_via_quickjs() {
        let (r, ctx) = registry_with_gravity();
        ctx.gravity.set(-9.81);

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        jsctx.with(|jsctx| {
            for p in r.iter() {
                (p.quickjs_installer)(&jsctx).unwrap();
            }
            let _: () = jsctx.eval("worldSetGravity(3.5)").unwrap();
        });
        assert!((ctx.gravity.get() - 3.5).abs() < 1e-5);
    }

    #[test]
    fn set_gravity_ignores_nan_and_infinity() {
        let (r, ctx) = registry_with_gravity();
        ctx.gravity.set(-2.0);

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        jsctx.with(|jsctx| {
            for p in r.iter() {
                (p.quickjs_installer)(&jsctx).unwrap();
            }
            let _: () = jsctx.eval("worldSetGravity(NaN)").unwrap();
            let _: () = jsctx.eval("worldSetGravity(Infinity)").unwrap();
            let _: () = jsctx.eval("worldSetGravity(-Infinity)").unwrap();
        });
        assert_eq!(ctx.gravity.get(), -2.0);
    }

    #[test]
    fn get_gravity_callable_from_luau() {
        let (r, ctx) = registry_with_gravity();
        ctx.gravity.set(-12.0);

        let lua = mlua::Lua::new();
        for p in r.iter() {
            (p.luau_installer)(&lua).unwrap();
        }
        let got: f64 = lua.load("return worldGetGravity()").eval().unwrap();
        assert!((got - -12.0).abs() < 1e-5);
    }

    #[test]
    fn set_gravity_updates_value_via_luau() {
        let (r, ctx) = registry_with_gravity();
        ctx.gravity.set(-9.81);

        let lua = mlua::Lua::new();
        for p in r.iter() {
            (p.luau_installer)(&lua).unwrap();
        }
        let _: () = lua.load("worldSetGravity(-5.0)").eval().unwrap();
        assert!((ctx.gravity.get() - -5.0).abs() < 1e-6);
    }

    #[test]
    fn set_gravity_ignores_nan_and_infinity_via_luau() {
        let (r, ctx) = registry_with_gravity();
        ctx.gravity.set(-2.0);

        let lua = mlua::Lua::new();
        for p in r.iter() {
            (p.luau_installer)(&lua).unwrap();
        }
        let _: () = lua.load("worldSetGravity(math.huge)").eval().unwrap();
        let _: () = lua.load("worldSetGravity(-math.huge)").eval().unwrap();
        let _: () = lua.load("worldSetGravity(0/0)").eval().unwrap();
        assert!((ctx.gravity.get() - -2.0).abs() < 1e-6);
    }

    fn emitter_component()
    -> postretro_entities::components::billboard_emitter::BillboardEmitterComponent {
        postretro_entities::components::billboard_emitter::BillboardEmitterComponent {
            rate: 6.0,
            burst: None,
            spread: 0.4,
            lifetime: 3.0,
            velocity: [0.0, 0.8, 0.0],
            buoyancy: 0.2,
            drag: 0.8,
            size_over_lifetime: [0.3, 1.5].into(),
            opacity_over_lifetime: [0.0, 0.8, 0.6, 0.0].into(),
            color: [1.0, 1.0, 1.0],
            sprite: "smoke".to_string(),
            spin_rate: 0.0,
            spin_animation: None,
        }
    }

    /// Runs `worldQuery({ component, tag })` in QuickJS and returns the ids.
    fn queried_ids(r: &PrimitiveRegistry, component: &str, tag: Option<&str>) -> Vec<u32> {
        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        jsctx.with(|qjs| {
            install_all(r, &qjs);
            let tag = tag.map_or("null".to_string(), |tag| format!("{tag:?}"));
            let got: String = qjs
                .eval(format!(
                    "JSON.stringify(worldQuery({{ component: {component:?}, tag: {tag} }}).map(h => h.id))"
                ))
                .unwrap();
            serde_json::from_str(&got).unwrap()
        })
    }

    // A light or emitter a spawned NPC carries never appears, even when the
    // NPC carries the queried tag through its spawner's `spawned_tags`. Map-placed instances (no
    // provenance) still do.
    #[test]
    fn world_query_light_and_emitter_exclude_ones_carried_by_a_spawned_npc() {
        let _level = LevelDataContext::enter();
        const TAG: &str = "lamp";
        let (ctx, map_light) = test_ctx_with_light(false, Some(TAG));
        let (map_emitter, spawner) = {
            let mut reg = ctx.registry.borrow_mut();
            let emitter = reg
                .try_spawn(Transform::default(), &[TAG.to_string()])
                .unwrap();
            reg.set_component(emitter, emitter_component()).unwrap();
            let spawner = reg
                .try_spawn(Transform::default(), &[TAG.to_string()])
                .unwrap();
            reg.set_component(
                spawner,
                postretro_entities::components::spawner::SpawnerComponent {
                    archetype_name: "cultist".to_string(),
                    count: 2,
                    spawned_tags: vec![TAG.to_string()],
                    keep_corpse: false,
                    resolved: true,
                },
            )
            .unwrap();
            (emitter, spawner)
        };
        let mut descriptor =
            crate::scripting::builtins::data_archetype_test_fixtures::behavior_enemy_descriptor(
                "cultist",
            );
        descriptor.light = Some(
            postretro_scripting_core::data_descriptors::LightDescriptor {
                color: [1.0, 0.5, 0.25],
                intensity: 3.0,
                range: 12.0,
                is_dynamic: true,
            },
        );
        descriptor.emitter = Some(emitter_component());
        let spawn_context = crate::spawner::SpawnContext::default();
        spawn_context.replace_level_data(
            [("cultist".to_string(), descriptor)].into_iter().collect(),
            None,
            &[],
        );
        crate::spawner::spawn_from_spawner_member(
            &mut ctx.registry.borrow_mut(),
            spawner,
            &spawn_context,
        );
        {
            // Precondition: the spawned NPCs carry a light, an emitter and the tag.
            let reg = ctx.registry.borrow();
            let carried_lights = reg
                .query_by_component_and_tag(ComponentKind::Light, Some(TAG))
                .count();
            let carried_emitters = reg
                .query_by_component_and_tag(ComponentKind::BillboardEmitter, Some(TAG))
                .count();
            assert_eq!(carried_lights, 3, "the map light plus two spawned carriers");
            assert_eq!(
                carried_emitters, 3,
                "the map emitter plus two spawned carriers"
            );
        }

        let r = registry_for(ctx);
        for tag in [Some(TAG), None] {
            assert_eq!(queried_ids(&r, "light", tag), vec![map_light.to_raw()]);
            assert_eq!(queried_ids(&r, "emitter", tag), vec![map_emitter.to_raw()]);
        }
    }

    // Spawner is a map query kind with the identity snapshot shape movers and
    // triggers use (id, position, tags), plus the `spawnedTags` its spawns carry.
    #[test]
    fn world_query_spawner_returns_identity_snapshots_in_both_runtimes() {
        let _level = LevelDataContext::enter();
        let ctx = ScriptCtx::new();
        let spawner = {
            let mut reg = ctx.registry.borrow_mut();
            let id = reg
                .try_spawn(
                    Transform {
                        position: Vec3::new(1.0, 2.0, 3.0),
                        ..Transform::default()
                    },
                    &["closet".to_string()],
                )
                .unwrap();
            reg.set_component(
                id,
                postretro_entities::components::spawner::SpawnerComponent {
                    archetype_name: "cultist".to_string(),
                    count: 2,
                    spawned_tags: vec!["wave_1".to_string(), "wave_2".to_string()],
                    keep_corpse: false,
                    resolved: true,
                },
            )
            .unwrap();
            // A tagged non-spawner never answers a spawner query.
            reg.try_spawn(Transform::default(), &["closet".to_string()])
                .unwrap();
            id
        };
        let r = registry_for(ctx);
        let expected = json!([{
            "id": spawner.to_raw(),
            "position": { "x": 1, "y": 2, "z": 3 },
            "tags": ["closet"],
            "spawnedTags": ["wave_1", "wave_2"],
        }]);

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        jsctx.with(|qjs| {
            install_all(&r, &qjs);
            let got: String = qjs
                .eval(r#"JSON.stringify(worldQuery({ component: "spawner", tag: "closet" }))"#)
                .unwrap();
            let got: serde_json::Value = serde_json::from_str(&got).unwrap();
            assert_eq!(got, expected);
            let none: String = qjs
                .eval(r#"JSON.stringify(worldQuery({ component: "spawner", tag: "absent" }))"#)
                .unwrap();
            assert_eq!(none, "[]");
        });

        let lua = mlua::Lua::new();
        install_all_lua(&r, &lua);
        let (count, id, z, spawned): (i64, u32, f64, String) = lua
            .load(
                r#"
                local hs = worldQuery({ component = "spawner" })
                return #hs, hs[1].id, hs[1].position.z, table.concat(hs[1].spawnedTags, " ")
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(
            (count, id, z, spawned.as_str()),
            (1, spawner.to_raw(), 3.0, "wave_1 wave_2")
        );
    }

    /// One map holding a member of every kind that carries verbs, tagged `m`,
    /// plus a spawner with `spawnedTags`.
    fn member_ctx() -> (ScriptCtx, EntityId, EntityId, EntityId, EntityId) {
        let (ctx, light) = test_ctx_with_light(false, Some("m"));
        let mover = add_mover(&ctx, Some("m"));
        let trigger = add_trigger(&ctx, Some("m"));
        let spawner = {
            let mut reg = ctx.registry.borrow_mut();
            let id = reg
                .try_spawn(Transform::default(), &["m".to_string()])
                .unwrap();
            reg.set_component(
                id,
                postretro_entities::components::spawner::SpawnerComponent {
                    archetype_name: "cultist".to_string(),
                    count: 2,
                    spawned_tags: vec!["closet".to_string()],
                    keep_corpse: false,
                    resolved: true,
                },
            )
            .unwrap();
            id
        };
        (ctx, light, mover, trigger, spawner)
    }

    // Each map kind's member carries exactly its kind's verbs, baking the
    // member's id into the step; TS and Luau (colon calls) agree byte for byte.
    #[test]
    fn get_map_entities_wraps_each_kind_in_its_member_handle_in_both_runtimes() {
        use mlua::LuaSerdeExt as _;
        let _level = LevelDataContext::enter();
        let (ctx, light, mover, trigger, spawner) = member_ctx();
        let r = registry_for(ctx);

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        let ts: serde_json::Value = jsctx.with(|qjs| {
            install_all(&r, &qjs);
            postretro_scripting_core::quickjs::evaluate_prelude(&qjs).unwrap();
            let json: String = qjs
                .eval(
                    r#"
                    const m = getMapEntities("mover", { tag: "m" })[0];
                    const t = getMapEntities("trigger", { tag: "m" })[0];
                    const s = getMapEntities("spawner", { tag: "m" })[0];
                    const l = getMapEntities("light", { tag: "m" })[0];
                    JSON.stringify({
                      start: m.start(),
                      arm: t.arm(),
                      on: t.on("enter", ["closet.reveal"]),
                      fire: s.fire(),
                      spawnedTags: s.spawnedTags,
                      pulseId: l.pulse({ min: 0, max: 1, periodMs: 400 })[0].id,
                      lightHasStart: typeof l.start,
                      spawnerHasArm: typeof s.arm,
                    })
                    "#,
                )
                .unwrap();
            serde_json::from_str(&json).unwrap()
        });

        let lua = mlua::Lua::new();
        install_all_lua(&r, &lua);
        postretro_scripting_core::luau_prelude::evaluate_prelude(&lua, None).unwrap();
        let value: mlua::Value = lua
            .load(
                r#"
                local m = getMapEntities("mover", { tag = "m" })[1]
                local t = getMapEntities("trigger", { tag = "m" })[1]
                local s = getMapEntities("spawner", { tag = "m" })[1]
                local l = getMapEntities("light", { tag = "m" })[1]
                return {
                  start = m:start(),
                  arm = t:arm(),
                  on = t:on("enter", { "closet.reveal" }),
                  fire = s:fire(),
                  spawnedTags = s.spawnedTags,
                  pulseId = l:pulse({ min = 0, max = 1, periodMs = 400 })[1].id,
                  lightHasStart = type(l.start),
                  spawnerHasArm = type(s.arm),
                }
                "#,
            )
            .eval()
            .unwrap();
        let mut luau: serde_json::Value = lua.from_value(value).unwrap();
        // JS `typeof` spells an absent field "undefined"; Luau `type` spells it "nil".
        for field in ["lightHasStart", "spawnerHasArm"] {
            assert_eq!(luau[field], "nil", "{field}");
            luau[field] = json!("undefined");
        }

        assert_eq!(ts, luau, "TS and Luau member handles diverged");
        assert_eq!(
            ts,
            json!({
                "start": [{ "id": mover.to_raw(), "primitive": "moverStart", "args": {} }],
                "arm": [{ "id": trigger.to_raw(), "primitive": "armTrigger", "args": {} }],
                "on": { "trigger": trigger.to_raw(), "event": "enter", "fire": ["closet.reveal"] },
                "fire": [{ "id": spawner.to_raw(), "primitive": "spawnFromSpawner" }],
                "spawnedTags": ["closet"],
                "pulseId": light.to_raw(),
                "lightHasStart": "undefined",
                "spawnerHasArm": "undefined",
            })
        );
    }

    // An emissive member exposes the authored range and the scripted
    // brightness and colour, not the animation; its verbs bake its id into
    // `setEmissiveAnimation` steps. TS and Luau agree byte for byte.
    #[test]
    fn get_map_entities_wraps_emissive_volumes_in_both_runtimes() {
        use mlua::LuaSerdeExt as _;
        let _level = LevelDataContext::enter();
        let (ctx, _) = test_ctx_with_light(false, None);
        let sign = {
            let mut reg = ctx.registry.borrow_mut();
            let id = reg
                .try_spawn(
                    Transform {
                        position: Vec3::new(1.5, 2.5, 3.5),
                        ..Transform::default()
                    },
                    &["bar_sign".to_string()],
                )
                .unwrap();
            // Non-integral values throughout: each runtime's JSON spells an
            // integral float as an integer.
            let mut volume =
                postretro_entities::EmissiveVolumeComponent::authored(0.5, 4.5, [0.75, 0.5, 0.25]);
            volume.brightness = 0.75;
            volume.install_animation(postretro_entities::EmissiveAnimation {
                period_ms: 100.0,
                play_count: None,
                brightness: vec![0.0, 1.0],
            });
            reg.set_component(id, volume).unwrap();
            id
        };
        let r = registry_for(ctx);

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        let ts: serde_json::Value = jsctx.with(|qjs| {
            install_all(&r, &qjs);
            postretro_scripting_core::quickjs::evaluate_prelude(&qjs).unwrap();
            let json: String = qjs
                .eval(
                    r#"
                    const signs = getMapEntities("emissive", { tag: "bar_sign" });
                    const e = signs[0];
                    JSON.stringify({
                      count: signs.length,
                      id: e.id,
                      tags: e.tags,
                      position: e.position,
                      component: e.component,
                      flicker: e.flicker({ min: 0.3, max: 1, rate: 6 })[0].primitive,
                    })
                    "#,
                )
                .unwrap();
            serde_json::from_str(&json).unwrap()
        });

        let lua = mlua::Lua::new();
        install_all_lua(&r, &lua);
        postretro_scripting_core::luau_prelude::evaluate_prelude(&lua, None).unwrap();
        let value: mlua::Value = lua
            .load(
                r#"
                local signs = getMapEntities("emissive", { tag = "bar_sign" })
                local e = signs[1]
                return {
                  count = #signs,
                  id = e.id,
                  tags = e.tags,
                  position = e.position,
                  component = e.component,
                  flicker = e:flicker({ min = 0.3, max = 1, rate = 6 })[1].primitive,
                }
                "#,
            )
            .eval()
            .unwrap();
        let luau: serde_json::Value = lua.from_value(value).unwrap();

        assert_eq!(ts, luau, "TS and Luau emissive members diverged");
        assert_eq!(
            ts,
            json!({
                "count": 1,
                "id": sign.to_raw(),
                "tags": ["bar_sign"],
                "position": { "x": 1.5, "y": 2.5, "z": 3.5 },
                "component": { "min": 0.5, "max": 4.5, "brightness": 0.75, "color": [0.75, 0.5, 0.25] },
                "flicker": "setEmissiveAnimation",
            })
        );
    }

    /// Ghost links as level install spawns them: map order, tags, no runtime
    /// state on the snapshot.
    fn add_ghost_link(ctx: &ScriptCtx, index: u16, x: f32, tags: &[&str]) -> EntityId {
        let mut reg = ctx.registry.borrow_mut();
        let tags: Vec<String> = tags.iter().map(|tag| tag.to_string()).collect();
        let id = reg
            .try_spawn(
                Transform {
                    position: Vec3::new(x, 2.0, 3.0),
                    ..Transform::default()
                },
                &tags,
            )
            .unwrap();
        reg.set_component(
            id,
            postretro_entities::GhostLinkComponent {
                index,
                source_entity: 10 + u32::from(index),
                armed: true,
                members: 0b1111,
                filter: Default::default(),
            },
        )
        .unwrap();
        id
    }

    // `getMapEntities("ghostLink", { tag })` returns the tagged links in
    // map order with `id`, `position` and `tags`, each verb baking its id into
    // a step; a tag no link carries returns `[]` silently. TS and Luau agree.
    #[test]
    fn ghost_link_members_query_in_map_order_and_build_their_steps_in_both_runtimes() {
        use mlua::LuaSerdeExt as _;
        let _level = LevelDataContext::enter();
        let capture = postretro_test_log_capture::LogCapture::start();
        let ctx = ScriptCtx::new();
        let first = add_ghost_link(&ctx, 0, 1.0, &["vault_echo", "east"]);
        add_ghost_link(&ctx, 1, 2.0, &["other"]);
        let second = add_ghost_link(&ctx, 2, 4.0, &["vault_echo"]);
        let r = registry_for(ctx);

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        let ts: serde_json::Value = jsctx.with(|qjs| {
            install_all(&r, &qjs);
            postretro_scripting_core::quickjs::evaluate_prelude(&qjs).unwrap();
            let json: String = qjs
                .eval(
                    r#"
                    const echoes = getMapEntities("ghostLink", { tag: "vault_echo" });
                    JSON.stringify({
                      members: echoes.map((l) => ({ id: l.id, position: l.position, tags: l.tags })),
                      absent: getMapEntities("ghostLink", { tag: "absent" }),
                      all: getMapEntities("ghostLink").length,
                      arm: echoes[0].arm(),
                      disarm: echoes[1].disarm(),
                      members2: echoes[0].setMembers({ projectiles: false }),
                      filter: echoes[1].setColorFilter({ tint: [1, 0.5, 0.25], opacity: 0.5, periodMs: 1500 }),
                    })
                    "#,
                )
                .unwrap();
            serde_json::from_str(&json).unwrap()
        });

        let lua = mlua::Lua::new();
        install_all_lua(&r, &lua);
        postretro_scripting_core::luau_prelude::evaluate_prelude(&lua, None).unwrap();
        let value: mlua::Value = lua
            .load(
                r#"
                local echoes = getMapEntities("ghostLink", { tag = "vault_echo" })
                local members = {}
                for i, l in ipairs(echoes) do
                  members[i] = { id = l.id, position = l.position, tags = l.tags }
                end
                local absent = getMapEntities("ghostLink", { tag = "absent" })
                assert(#absent == 0 and next(absent) == nil, "absent tag: empty")
                return {
                  members = members,
                  all = #getMapEntities("ghostLink"),
                  arm = echoes[1]:arm(),
                  disarm = echoes[2]:disarm(),
                  members2 = echoes[1]:setMembers({ projectiles = false }),
                  filter = echoes[2]:setColorFilter({ tint = { 1, 0.5, 0.25 }, opacity = 0.5, periodMs = 1500 }),
                  bridgeHidden = wrapGhostLinkEntity == nil,
                }
                "#,
            )
            .eval()
            .unwrap();
        let mut luau: serde_json::Value = lua.from_value(value).unwrap();
        assert_eq!(luau["bridgeHidden"], true, "the wrapper bridge is cleared");
        luau.as_object_mut().unwrap().remove("bridgeHidden");
        luau["absent"] = json!([]);

        assert_eq!(ts, luau, "TS and Luau ghost-link members diverged");
        let (a, b) = (first.to_raw(), second.to_raw());
        assert_eq!(
            ts,
            json!({
                "members": [
                    { "id": a, "position": { "x": 1, "y": 2, "z": 3 }, "tags": ["vault_echo", "east"] },
                    { "id": b, "position": { "x": 4, "y": 2, "z": 3 }, "tags": ["vault_echo"] },
                ],
                "absent": [],
                "all": 3,
                "arm": [{ "id": a, "primitive": "armGhostLink", "args": {} }],
                "disarm": [{ "id": b, "primitive": "disarmGhostLink", "args": {} }],
                "members2": [{ "id": a, "primitive": "setGhostLinkMembers", "args": { "projectiles": false } }],
                "filter": [{
                    "id": b,
                    "primitive": "setGhostLinkColorFilter",
                    "args": { "tint": [1, 0.5, 0.25], "opacity": 0.5, "periodMs": 1500 },
                }],
            })
        );
        assert!(
            capture
                .records()
                .iter()
                .all(|record| record.level > log::Level::Warn),
            "a query with no match is silent: {:?}",
            capture.records()
        );
    }

    fn add_seam(ctx: &ScriptCtx, index: u16, x: f32, tags: &[&str]) -> EntityId {
        let mut reg = ctx.registry.borrow_mut();
        let tags: Vec<String> = tags.iter().map(|tag| tag.to_string()).collect();
        let id = reg
            .try_spawn(
                Transform {
                    position: Vec3::new(x, 2.0, 3.0),
                    ..Transform::default()
                },
                &tags,
            )
            .unwrap();
        reg.set_component(
            id,
            postretro_entities::SeamComponent {
                index,
                source_entity: 20 + u32::from(index),
                name: format!("seam{index}"),
                armed: true,
                on_arrive: String::new(),
            },
        )
        .unwrap();
        id
    }

    // `getMapEntities("seam", { tag })` resolves to the entities carrying a
    // seam component, tagged from their map tags, in map order; each verb
    // bakes the seam's id into a step and `on("arrive")` builds its binding.
    // TS and Luau agree.
    #[test]
    fn seam_members_query_by_tag_and_build_their_steps_in_both_runtimes() {
        use mlua::LuaSerdeExt as _;
        let _level = LevelDataContext::enter();
        let ctx = ScriptCtx::new();
        let first = add_seam(&ctx, 0, 1.0, &["airlock", "east"]);
        add_seam(&ctx, 1, 2.0, &["other"]);
        let second = add_seam(&ctx, 2, 4.0, &["airlock"]);
        let r = registry_for(ctx);

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        let ts: serde_json::Value = jsctx.with(|qjs| {
            install_all(&r, &qjs);
            postretro_scripting_core::quickjs::evaluate_prelude(&qjs).unwrap();
            let json: String = qjs
                .eval(
                    r#"
                    const airlock = getMapEntities("seam", { tag: "airlock" });
                    JSON.stringify({
                      members: airlock.map((s) => ({ id: s.id, position: s.position, tags: s.tags })),
                      all: getMapEntities("seam").length,
                      arm: airlock[0].arm(),
                      disarm: airlock[1].disarm(),
                      on: airlock[0].on("arrive", ["airlock.sealed"]),
                    })
                    "#,
                )
                .unwrap();
            serde_json::from_str(&json).unwrap()
        });

        let lua = mlua::Lua::new();
        install_all_lua(&r, &lua);
        postretro_scripting_core::luau_prelude::evaluate_prelude(&lua, None).unwrap();
        let value: mlua::Value = lua
            .load(
                r#"
                local airlock = getMapEntities("seam", { tag = "airlock" })
                local members = {}
                for i, s in ipairs(airlock) do
                  members[i] = { id = s.id, position = s.position, tags = s.tags }
                end
                return {
                  members = members,
                  all = #getMapEntities("seam"),
                  arm = airlock[1]:arm(),
                  disarm = airlock[2]:disarm(),
                  on = airlock[1]:on("arrive", { "airlock.sealed" }),
                  bridgeHidden = wrapSeamEntity == nil,
                }
                "#,
            )
            .eval()
            .unwrap();
        let mut luau: serde_json::Value = lua.from_value(value).unwrap();
        assert_eq!(luau["bridgeHidden"], true, "the wrapper bridge is cleared");
        luau.as_object_mut().unwrap().remove("bridgeHidden");

        assert_eq!(ts, luau, "TS and Luau seam members diverged");
        let (a, b) = (first.to_raw(), second.to_raw());
        assert_eq!(
            ts,
            json!({
                "members": [
                    { "id": a, "position": { "x": 1, "y": 2, "z": 3 }, "tags": ["airlock", "east"] },
                    { "id": b, "position": { "x": 4, "y": 2, "z": 3 }, "tags": ["airlock"] },
                ],
                "all": 3,
                "arm": [{ "id": a, "primitive": "armSeam", "args": {} }],
                "disarm": [{ "id": b, "primitive": "disarmSeam", "args": {} }],
                "on": { "seam": a, "event": "arrive", "fire": ["airlock.sealed"] },
            })
        );
    }

    // A member query with no match returns an empty array in both runtimes.
    #[test]
    fn get_map_entities_returns_an_empty_array_on_no_match_in_both_runtimes() {
        let _level = LevelDataContext::enter();
        let (ctx, ..) = member_ctx();
        let r = registry_for(ctx);

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        jsctx.with(|qjs| {
            install_all(&r, &qjs);
            postretro_scripting_core::quickjs::evaluate_prelude(&qjs).unwrap();
            let got: String = qjs
                .eval(
                    r#"JSON.stringify(["mover", "trigger", "ghostLink", "light", "fog", "emissive", "emitter", "spawner"]
                        .map((kind) => getMapEntities(kind, { tag: "absent" })))"#,
                )
                .unwrap();
            assert_eq!(got, "[[],[],[],[],[],[],[],[]]");
        });

        let lua = mlua::Lua::new();
        install_all_lua(&r, &lua);
        postretro_scripting_core::luau_prelude::evaluate_prelude(&lua, None).unwrap();
        let empties: i64 = lua
            .load(
                r#"
                local empties = 0
                for _, kind in { "mover", "trigger", "ghostLink", "light", "fog", "emissive", "emitter", "spawner" } do
                  local members = getMapEntities(kind, { tag = "absent" })
                  if type(members) == "table" and #members == 0 and next(members) == nil then
                    empties += 1
                  end
                end
                return empties
                "#,
            )
            .eval()
            .unwrap();
        assert_eq!(empties, 8);
    }

    // The SDK's `getGravity` / `setGravity` behave as `world.getGravity` /
    // `world.setGravity` did, in both runtimes: a read sees the seeded value, a
    // finite write lands, and a non-finite write warns and leaves gravity as it
    // was.
    #[test]
    fn sdk_gravity_reads_writes_and_warns_on_non_finite_in_both_runtimes() {
        let (r, ctx) = registry_with_gravity();

        ctx.gravity.set(-7.5);
        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        let records = crate::scripting::reactions::log_capture::capture(|| {
            jsctx.with(|qjs| {
                install_all(&r, &qjs);
                postretro_scripting_core::quickjs::evaluate_prelude(&qjs).unwrap();
                let got: f64 = qjs.eval("getGravity()").unwrap();
                assert!((got - -7.5).abs() < 1e-5, "TS read got {got}");
                let _: () = qjs.eval("setGravity(3.5)").unwrap();
                let _: () = qjs.eval("setGravity(NaN)").unwrap();
                let _: () = qjs.eval("setGravity(Infinity)").unwrap();
            });
        });
        assert!(
            (ctx.gravity.get() - 3.5).abs() < 1e-5,
            "TS non-finite writes are no-ops"
        );
        let warnings = records
            .iter()
            .filter(|(level, message)| {
                *level == log::Level::Warn
                    && message.contains("setGravity: rejected non-finite value")
            })
            .count();
        assert_eq!(warnings, 2, "each TS non-finite write warns: {records:?}");

        ctx.gravity.set(-12.0);
        let lua = mlua::Lua::new();
        install_all_lua(&r, &lua);
        postretro_scripting_core::luau_prelude::evaluate_prelude(&lua, None).unwrap();
        let records = crate::scripting::reactions::log_capture::capture(|| {
            let got: f64 = lua.load("return getGravity()").eval().unwrap();
            assert!((got - -12.0).abs() < 1e-5, "Luau read got {got}");
            let _: () = lua.load("setGravity(-5.0)").exec().unwrap();
            let _: () = lua.load("setGravity(0/0)").exec().unwrap();
            let _: () = lua.load("setGravity(math.huge)").exec().unwrap();
        });
        assert!(
            (ctx.gravity.get() - -5.0).abs() < 1e-6,
            "Luau non-finite writes are no-ops"
        );
        let warnings = records
            .iter()
            .filter(|(level, message)| {
                *level == log::Level::Warn
                    && message.contains("setGravity: rejected non-finite value")
            })
            .count();
        assert_eq!(warnings, 2, "each Luau non-finite write warns: {records:?}");
    }
}
