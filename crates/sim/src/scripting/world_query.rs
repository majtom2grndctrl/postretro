// The level queries behind `getMapEntities` and `getMapGroups`: map-placed
// members as JSON snapshots, by kind, tag and map group.
// See: context/lib/scripting.md §12 (Entity addressing)

use postretro_entities::components::spawner::SpawnerComponent;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::{
    ComponentKind, ComponentValue, EntityId, EntityRegistry, ScriptCtx, ScriptError, Transform,
};
use postretro_lighting::script_primitives as light;
use postretro_scripting_core::primitive_adapters::{JsonValue, WorldQueryFilterInput};
use postretro_scripting_core::primitives_registry::{ContextScope, PrimitiveRegistry};
use serde_json::{Map, Value};

/// Which members a query answers: those carrying `tag`, inside `map_group`.
/// Each half reaches everything when absent.
struct Members<'a> {
    tag: Option<&'a str>,
    map_group: Option<u32>,
}

impl Members<'_> {
    /// Members of one kind, in the order the level placed them.
    fn of<'r>(
        &'r self,
        reg: &'r EntityRegistry,
        kind: ComponentKind,
    ) -> impl Iterator<Item = (EntityId, &'r ComponentValue)> {
        reg.query_by_component_and_tag(kind, self.tag)
            .filter(|(id, _)| self.reaches(reg, *id))
    }

    fn reaches(&self, reg: &EntityRegistry, id: EntityId) -> bool {
        is_map_placed(reg, id)
            && !reg.is_hidden_from_scripts(id)
            && self
                .map_group
                .is_none_or(|group| reg.map_groups().holds(group, id))
    }
}

const WORLD_QUERY_DOC: &str = "Return an array of raw entity snapshots matching the filter. Raises outside a level's data script (module evaluation or `setupLevel`). \
     Returns map-placed instances only; an entity a runtime spawn carries never appears. \
     Filter shape: { component: \"light\" | \"transform\" | \"emitter\" | \"fog_volume\" | \"emissive_volume\" | \"kinematic_mover\" | \"trigger_volume\" | \"teleporter\" | \"ghost_link\" | \"spawner\" | \"projectile_trap\" | \"attack_pool\" | \"seam\" | \"item_spawn\" | \"sprite_visual\", tag?: string, mapGroup?: number }. \
     `mapGroup` keeps to one group from `worldGroupQuery`, and to the groups inside it. \
     `\"sprite_visual\"` always returns `[]` (engine-managed). \
     Unknown component values raise InvalidArgument. \
     The SDK's `getMapEntities`, global and on a map group (`map_entities.ts`), lowers to it and wraps each snapshot in its kind's member handle; the raw primitive is absent from author-facing typedefs.";

/// Collect transform handles as JSON. Every live entity carries `Transform`,
/// so this is effectively an entity query filtered only by tag.
fn collect_transform_handles_json(ctx: &ScriptCtx, members: &Members) -> serde_json::Value {
    let reg = ctx.registry.borrow();
    let mut arr: Vec<Value> = Vec::new();
    for (id, value) in members.of(&reg, ComponentKind::Transform) {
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

/// Collect billboard-emitter handles as JSON. `BillboardEmitterComponent`
/// serializes in camelCase, so it needs no manual mapping.
fn collect_emitter_handles_json(ctx: &ScriptCtx, members: &Members) -> serde_json::Value {
    let reg = ctx.registry.borrow();
    let mut arr: Vec<Value> = Vec::new();
    for (id, value) in members.of(&reg, ComponentKind::BillboardEmitter) {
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
fn collect_fog_volume_handles_json(ctx: &ScriptCtx, members: &Members) -> serde_json::Value {
    let reg = ctx.registry.borrow();
    let mut arr: Vec<Value> = Vec::new();
    for (id, value) in members.of(&reg, ComponentKind::FogVolume) {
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
fn collect_emissive_volume_handles_json(ctx: &ScriptCtx, members: &Members) -> serde_json::Value {
    let reg = ctx.registry.borrow();
    let mut arr: Vec<Value> = Vec::new();
    for (id, value) in members.of(&reg, ComponentKind::EmissiveVolume) {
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
    members: &Members,
) -> serde_json::Value {
    let reg = ctx.registry.borrow();
    let mut arr = Vec::new();
    for (id, _) in members.of(&reg, kind) {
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

const WORLD_GROUP_QUERY_DOC: &str = "Return the level's map groups with this name, in map order and nested ones included, as an array of { id: number }. Raises outside a level's data script (module evaluation or `setupLevel`). \
     A group nothing in `worldQuery` can reach is not returned, and a group with no name answers no name. \
     The SDK's `getMapGroups` (`map_entities.ts`) lowers to it and wraps each in a map group handle; the raw primitive is absent from author-facing typedefs.";

/// Map members and map groups exist only once a level is installed, so their
/// queries raise outside a level's data script (module evaluation or
/// `setupLevel`) — in a mod start script, mod init, or the definition context.
/// `call` names the SDK spelling the author wrote and the raw primitive.
/// See: context/lib/scripting.md §12 (Entity addressing).
fn require_level_data_context(call: &str) -> Result<(), ScriptError> {
    if postretro_scripting_core::level_data_context::in_level_data_context() {
        return Ok(());
    }
    Err(ScriptError::InvalidArgument {
        reason: format!(
            "{call} is available only during a level data script's \
             module evaluation or `setupLevel`; no level's map entities exist in a mod \
             start script or mod init"
        ),
    })
}

/// Answer one `worldQuery`. An unknown component name is an
/// `InvalidArgument`.
fn world_query(ctx: &ScriptCtx, filter: &WorldQueryFilterInput) -> Result<Value, ScriptError> {
    let members = &Members {
        tag: filter.tag.as_deref(),
        map_group: filter.map_group,
    };
    let identity = |kind| collect_identity_snapshots_json(ctx, kind, members);
    Ok(match filter.component.as_str() {
        "light" => {
            let mut handles = light::collect_light_handles(ctx, members.tag);
            {
                let reg = ctx.registry.borrow();
                handles.retain(|handle| members.reaches(&reg, handle.id()));
            }
            light::handles_to_json(handles)
        }
        "transform" => collect_transform_handles_json(ctx, members),
        "emitter" => collect_emitter_handles_json(ctx, members),
        "fog_volume" => collect_fog_volume_handles_json(ctx, members),
        "emissive_volume" => collect_emissive_volume_handles_json(ctx, members),
        "kinematic_mover" => identity(ComponentKind::KinematicMover),
        "trigger_volume" => identity(ComponentKind::TriggerVolume),
        "teleporter" => identity(ComponentKind::Teleporter),
        "ghost_link" => identity(ComponentKind::GhostLink),
        "spawner" => identity(ComponentKind::Spawner),
        "projectile_trap" => identity(ComponentKind::ProjectileTrap),
        "attack_pool" => identity(ComponentKind::AttackPool),
        "seam" => identity(ComponentKind::Seam),
        "item_spawn" => identity(ComponentKind::ItemSpawn),
        // Sprite visuals are engine-managed.
        "sprite_visual" => Value::Array(Vec::new()),
        other => {
            return Err(ScriptError::InvalidArgument {
                reason: format!(
                    "worldQuery: unknown component `{other}`; supported: \
                     \"light\" | \"transform\" | \"emitter\" | \"fog_volume\" | \"emissive_volume\" | \"kinematic_mover\" | \"trigger_volume\" | \"teleporter\" | \"ghost_link\" | \"spawner\" | \"projectile_trap\" | \"attack_pool\" | \"seam\" | \"item_spawn\" | \"sprite_visual\""
                ),
            });
        }
    })
}

/// The groups with this name. A group the author gave no name has an empty
/// one, which no query matches.
fn world_group_query(ctx: &ScriptCtx, name: &str) -> Value {
    let reg = ctx.registry.borrow();
    reg.map_groups()
        .groups()
        .iter()
        .enumerate()
        .filter(|(_, group)| !name.is_empty() && group.name == name)
        .map(|(index, _)| serde_json::json!({ "id": index }))
        .collect()
}

/// Register `worldQuery` and `worldGroupQuery`. Both install in the definition
/// and data contexts, and raise outside a level data context.
pub(super) fn register_world_queries(registry: &mut PrimitiveRegistry, ctx: ScriptCtx) {
    registry
        .register("worldQuery", {
            let ctx = ctx.clone();
            move |filter: WorldQueryFilterInput| -> Result<JsonValue, ScriptError> {
                require_level_data_context("getMapEntities (worldQuery)")?;
                world_query(&ctx, &filter).map(JsonValue)
            }
        })
        .scope(ContextScope::Both)
        .doc(WORLD_QUERY_DOC)
        .param("filter", "WorldQueryFilter")
        .finish();
    registry
        .register("worldGroupQuery", {
            move |name: String| -> Result<JsonValue, ScriptError> {
                require_level_data_context("getMapGroups (worldGroupQuery)")?;
                Ok(JsonValue(world_group_query(&ctx, &name)))
            }
        })
        .scope(ContextScope::Both)
        .doc(WORLD_GROUP_QUERY_DOC)
        .param("name", "String")
        .finish();
}

#[cfg(test)]
mod hidden_entity_tests;
#[cfg(test)]
mod map_group_tests;
