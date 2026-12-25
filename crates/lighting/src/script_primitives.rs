// Light-domain scripting primitives: `setLightAnimation` definition, member
// sequence, and fire-time tag-targeted reaction handlers.
// Also owns world-query shared typedef registrations to preserve SDK typedef order:
// `WorldQueryComponent`, `WorldQueryFilter`, `Entity`, and `EmitterEntity`.
// See: context/lib/scripting.md

use postretro_entities::components::light::{LightAnimation, LightComponent, LightKind};
use postretro_entities::{
    Component, ComponentKind, EntityId, EntityRegistry, RegistryError, ScriptCtx, ScriptError,
};
use postretro_foundation::Vec3Lit;
use postretro_scripting_core::primitives_registry::{ContextScope, PrimitiveRegistry};
use postretro_scripting_core::reaction_registry::{ReactionError, ReactionPrimitiveRegistry};
use postretro_scripting_core::sequence::{SequenceError, SequencedPrimitiveRegistry};

/// A single entity-handle snapshot produced by `worldQuery`. Carries the
/// `EntityId` plus a read-only copy of the live component data at query time.
#[derive(Debug, Clone)]
pub struct LightQueryHandle {
    id: EntityId,
    component: LightComponent,
    tags: Vec<String>,
}

impl LightQueryHandle {
    /// The queried light entity, for caller-side filtering before
    /// [`handles_to_json`].
    pub fn id(&self) -> EntityId {
        self.id
    }
}

pub fn collect_light_handles(ctx: &ScriptCtx, tag: Option<&str>) -> Vec<LightQueryHandle> {
    let reg = ctx.registry.borrow();
    let mut out = Vec::new();
    for (id, value) in reg.query_by_component_and_tag(ComponentKind::Light, tag) {
        let Some(light) = LightComponent::from_value(value) else {
            continue;
        };
        let tags = reg.get_tags(id).unwrap_or(&[]).to_vec();
        out.push(LightQueryHandle {
            id,
            component: light.clone(),
            tags,
        });
    }
    out
}

/// Serialize a handle slice into the JSON array returned to scripts. The SDK
/// wrappers (`sdk/lib/entities/lights.ts` and `lights.luau`) call
/// `wrapLightEntity` on each entry to attach script-facing methods.
pub fn handles_to_json(handles: Vec<LightQueryHandle>) -> serde_json::Value {
    use serde_json::{Map, Value};
    let arr: Vec<Value> = handles
        .into_iter()
        .map(|h| {
            // `LightComponent` carries `#[serde(rename_all = "camelCase")]`,
            // so direct serialization yields the script-facing key shape.
            let mut comp =
                serde_json::to_value(&h.component).expect("LightComponent always serializes");
            // `animated_slot` and `follow_transform` are bridge-routing
            // metadata, not part of the authored LightComponent surface. Keep
            // them in engine storage but remove them from script snapshots.
            if let Value::Object(fields) = &mut comp {
                fields.remove("animatedSlot");
                fields.remove("followTransform");
                if let Some(Value::Object(animation)) = fields.get_mut("animation") {
                    animation.remove("radius");
                }
            }
            let mut obj = Map::with_capacity(5);
            obj.insert("id".to_string(), Value::from(h.id.to_raw()));
            let [x, y, z] = h.component.origin;
            let mut position = Map::with_capacity(3);
            position.insert("x".to_string(), Value::from(x as f64));
            position.insert("y".to_string(), Value::from(y as f64));
            position.insert("z".to_string(), Value::from(z as f64));
            obj.insert("position".to_string(), Value::Object(position));
            obj.insert("isDynamic".to_string(), Value::from(h.component.is_dynamic));
            obj.insert(
                "tags".to_string(),
                Value::Array(h.tags.into_iter().map(Value::String).collect()),
            );
            obj.insert("component".to_string(), comp);
            Value::Object(obj)
        })
        .collect();
    Value::Array(arr)
}

fn validate_and_normalize(
    mut anim: LightAnimation,
    target: &LightComponent,
) -> Result<LightAnimation, ScriptError> {
    if !anim.period_ms.is_finite() || anim.period_ms <= 0.0 {
        return Err(ScriptError::InvalidArgument {
            reason: format!("periodMs must be > 0 (got {})", anim.period_ms),
        });
    }
    if anim.radius.is_some() {
        return Err(ScriptError::InvalidArgument {
            reason:
                "radius animation is engine-internal and cannot be authored by setLightAnimation"
                    .into(),
        });
    }
    if let Some(ref b) = anim.brightness
        && b.is_empty()
    {
        return Err(ScriptError::InvalidArgument {
            reason: "brightness channel present but empty (use null to omit)".into(),
        });
    }
    // Brightness and color are validated, not rejected by `is_dynamic`: static
    // lights with an animated compose slot route per-frame radiance through the
    // baked compose path, including dominant direction and SDF visibility.
    // Rejecting them would confuse bake participation with animation support.
    if let Some(ref c) = anim.color
        && c.is_empty()
    {
        return Err(ScriptError::InvalidArgument {
            reason: "color channel present but empty (use null to omit)".into(),
        });
    }
    // An area light has no direction to sweep: its emitter is the polygons
    // its brushes fix at build time. The build-time membership pass
    // (`script-compiler` `light_membership.rs`) gives a refused step no start
    // state, so both hosts agree the step never ran.
    if target.light_type == LightKind::Area && anim.direction.is_some() {
        return Err(ScriptError::InvalidArgument {
            reason: "a direction channel (sweep) is not supported on an area light".into(),
        });
    }
    if let Some(ref mut dirs) = anim.direction {
        if dirs.is_empty() {
            return Err(ScriptError::InvalidArgument {
                reason: "direction channel present but empty (use null to omit)".into(),
            });
        }
        for (i, sample) in dirs.iter_mut().enumerate() {
            let [x, y, z] = sample.as_f32_3();
            let len_sq = x * x + y * y + z * z;
            if !len_sq.is_finite() || len_sq <= 1.0e-12 {
                return Err(ScriptError::InvalidArgument {
                    reason: format!(
                        "direction sample {i} has zero / non-finite length ({:?})",
                        sample
                    ),
                });
            }
            let len = len_sq.sqrt();
            // Unit-length invariant enforced here — GPU evaluator assumes normalized direction.
            *sample = Vec3Lit([x / len, y / len, z / len]);
        }
    }
    // rem_euclid matches the GPU evaluator's phase wrap behavior.
    if let Some(p) = anim.phase {
        let normalized = if p.is_finite() {
            p.rem_euclid(1.0)
        } else {
            0.0
        };
        anim.phase = Some(normalized);
    }
    Ok(anim)
}

fn apply_light_animation(
    ctx: &ScriptCtx,
    id: EntityId,
    animation: Option<LightAnimation>,
) -> Result<(), ScriptError> {
    let mut reg = ctx.registry.borrow_mut();
    apply_light_animation_inner(&mut reg, id, animation)
}

/// Takes an already-borrowed registry to avoid a second `borrow_mut` on the same `RefCell` guard.
pub(crate) fn apply_light_animation_inner(
    registry: &mut EntityRegistry,
    id: EntityId,
    animation: Option<LightAnimation>,
) -> Result<(), ScriptError> {
    let current = registry
        .get_component::<LightComponent>(id)
        .map_err(ScriptError::from)?
        .clone();

    let validated = match animation {
        Some(a) => Some(validate_and_normalize(a, &current)?),
        None => None,
    };

    commit_light_animation(registry, id, validated).map_err(ScriptError::from)
}

/// Write an already-validated animation onto `id`'s light. Shared by the
/// single-target and tagged/group paths so both commit identically.
fn commit_light_animation(
    registry: &mut EntityRegistry,
    id: EntityId,
    validated: Option<LightAnimation>,
) -> Result<(), RegistryError> {
    let mut next = registry.get_component::<LightComponent>(id)?.clone();
    next.animation = validated;
    registry.set_component(id, next)
}

const SET_LIGHT_ANIM_DOC: &str = "Overwrite the LightComponent.animation on the given entity. Pass null/nil to clear. \
     Non-unit direction samples are silently normalized; zero-length direction samples \
     and empty channel arrays error with InvalidArgument, \
     as does a direction channel (sweep) on an Area light. Definition context.";

#[allow(clippy::arc_with_non_send_sync)]
pub fn register_light_entity_primitives(registry: &mut PrimitiveRegistry, ctx: ScriptCtx) {
    register_set_light_animation(registry, ctx);
}

fn register_set_light_animation(registry: &mut PrimitiveRegistry, ctx: ScriptCtx) {
    registry
        .register("setLightAnimation", {
            let ctx = ctx.clone();
            move |id: EntityId, animation: Option<LightAnimation>| -> Result<(), ScriptError> {
                apply_light_animation(&ctx, id, animation)
            }
        })
        .scope(ContextScope::DefinitionOnly)
        .doc(SET_LIGHT_ANIM_DOC)
        .param("id", "EntityId")
        .param("animation", "Option<LightAnimation>")
        .finish();
}

/// Resolve descriptor lights at fire time, including placements installed after
/// the level script assembled its reactions. Uses the same member validator.
pub fn register_light_reaction_primitives(registry: &mut ReactionPrimitiveRegistry) {
    registry.register("setLightAnimation", |registry, targets, args| {
        let animation: Option<LightAnimation> =
            serde_json::from_value(args.clone()).map_err(|error| {
                ReactionError::InvalidArgument {
                    reason: format!("setLightAnimation: failed to deserialize args: {error}"),
                }
            })?;
        // Validate every target before writing any: a refusal partway
        // through (a `sweep` reaching an area light among spots) must leave
        // every target as it was, on the host and, since nothing is captured
        // for replication, on every client (research.md O14).
        let mut writes = Vec::with_capacity(targets.len());
        for &id in targets {
            let Ok(current) = registry.get_component::<LightComponent>(id) else {
                log::warn!(
                    "[Scripting] setLightAnimation: entity {id} has no LightComponent; skipping"
                );
                continue;
            };
            let validated = match animation.clone() {
                Some(animation) => {
                    Some(validate_and_normalize(animation, current).map_err(|error| {
                        ReactionError::InvalidArgument {
                            reason: format!("setLightAnimation: target {id}: {error}"),
                        }
                    })?)
                }
                None => None,
            };
            writes.push((id, validated));
        }
        for (id, validated) in writes {
            commit_light_animation(registry, id, validated).map_err(|error| {
                ReactionError::InvalidArgument {
                    reason: format!("setLightAnimation: target {id}: {error}"),
                }
            })?;
        }
        Ok(())
    });
}

pub fn register_sequenced_light_primitives(
    registry: &mut SequencedPrimitiveRegistry,
    ctx: ScriptCtx,
) {
    registry.register("setLightAnimation", move |id, args| {
        let animation: Option<LightAnimation> =
            serde_json::from_value(args.clone()).map_err(|e| SequenceError::InvalidArgument {
                reason: format!("setLightAnimation: failed to deserialize args: {e}"),
            })?;
        apply_light_animation(&ctx, id, animation).map_err(script_to_sequence_error)
    });
}

fn script_to_sequence_error(err: ScriptError) -> SequenceError {
    match err {
        ScriptError::InvalidArgument { reason } => SequenceError::InvalidArgument { reason },
        // EntityNotFound is pre-filtered by dispatch_sequence; this arm is a defensive path.
        other => SequenceError::ExecutionFailed {
            reason: other.to_string(),
        },
    }
}

/// Complements the engine shared type registrar.
pub fn register_shared_types(registry: &mut PrimitiveRegistry) {
    registry
        .register_enum("LightKind")
        .variant("Point", "")
        .variant("Spot", "")
        .variant("Directional", "")
        .variant(
            "Area",
            "A `light_area` polygon light. `position` is its emitting faces' area-weighted centroid and `falloffRange` its resolved reach. Brightness and colour animate; `sweep` fails with InvalidArgument.",
        )
        .finish();
    registry
        .register_enum("FalloffKind")
        .variant("Linear", "")
        .variant("InverseDistance", "")
        .variant("InverseSquared", "")
        .finish();
    registry
        .register_type("LightAnimation")
        .field("periodMs", "f32", "Total period of the loop, in milliseconds.")
        .field(
            "phase",
            "Option<f32>",
            "Starting phase in [0.0, 1.0). Values outside this range are normalized via rem_euclid.",
        )
        .field(
            "playCount",
            "Option<u32>",
            "Total full periods to play; null loops forever.",
        )
        .field(
            "startActive",
            "Option<bool>",
            "Whether the animation starts in the active state. null defaults to true; false mirrors the FGD `_start_inactive` flag.",
        )
        .field(
            "brightness",
            "Option<Vec<f32>>",
            "Per-sample brightness curve.",
        )
        .field(
            "color",
            "Option<Vec<Vec3>>",
            "Per-sample color curve. Accepted on dynamic and authored static lights; baked indirect stays at the authored color.",
        )
        .field(
            "direction",
            "Option<Vec<Vec3>>",
            "Per-sample direction curve. Non-unit samples are silently normalized.",
        )
        .finish();
    registry
        .register_type("LightComponent")
        .field("origin", "Vec3", "")
        .field("lightType", "LightKind", "")
        .field("intensity", "f32", "")
        .field("color", "Vec3", "")
        .field("falloffModel", "FalloffKind", "")
        .field("falloffRange", "f32", "")
        .field("coneAngleInner", "Option<f32>", "")
        .field("coneAngleOuter", "Option<f32>", "")
        .field("coneDirection", "Option<Vec3>", "")
        .field("isDynamic", "bool", "")
        .field("animation", "Option<LightAnimation>", "")
        .finish();
    registry
        .register_enum("WorldQueryComponent")
        .doc("Engine component-name literals accepted by the raw `worldQuery` primitive that `getMapEntities` lowers to. New queryable component types extend this union.")
        .variant("light", "")
        .variant("transform", "")
        .variant("emitter", "")
        .variant("fog_volume", "")
        .variant("kinematic_mover", "")
        .variant("trigger_volume", "")
        .variant("spawner", "Map-placed `entity_spawner` instances: id, position, tags and spawnedTags (the tags each spawned NPC carries).")
        .variant("particle", "Always returns []. Engine-managed; scripts never iterate individual particles.")
        .variant("sprite_visual", "Always returns []. Engine-managed.")
        .finish();
    registry
        .register_type("WorldQueryFilter")
        .field(
            "component",
            "WorldQueryComponent",
            "Component name to query.",
        )
        .field(
            "tag",
            "Option<String>",
            "Optional tag filter (exact string match).",
        )
        .field(
            "mapGroup",
            "Option<u32>",
            "Optional map group filter: an `id` from `worldGroupQuery`.",
        )
        .finish();
    registry
        .register_type("Entity")
        .doc("Generic entity snapshot: id, position and tags.")
        .field("id", "EntityId", "")
        .field("position", "Vec3", "Entity position at query time.")
        .field(
            "tags",
            "Vec<String>",
            "The entity's tags at query time. Empty array if untagged.",
        )
        .finish();
    registry
        .register_type("EmitterEntity")
        .doc("Emitter member returned by `getMapEntities(\"emitter\")`: a snapshot only, with no verbs.")
        .field("id", "EntityId", "")
        .field("position", "Vec3", "Emitter position at query time (from the entity's Transform).")
        .field(
            "tags",
            "Vec<String>",
            "The entity's tags at query time. Empty array if untagged.",
        )
        .field(
            "component",
            "BillboardEmitterComponent",
            "Full emitter component snapshot at query time.",
        )
        .finish();
    registry
        .register_type("LightEntity")
        .doc("Light snapshot that `getMapEntities(\"light\")` wraps into a `LightEntityHandle`.")
        .field("id", "EntityId", "")
        .field("position", "Vec3", "Light origin at query time.")
        .field(
            "isDynamic",
            "bool",
            "Whether the light is driven by the runtime dynamic-light buffer. Static lights baked from FGD entities are not; descriptor-spawned lights always are.",
        )
        .field(
            "tags",
            "Vec<String>",
            "The entity's tags at query time. Empty array if untagged.",
        )
        .field(
            "component",
            "LightComponent",
            "Full component snapshot at query time.",
        )
        .finish();
    registry
        .register_type("MoverEntity")
        .doc("Mover snapshot that `getMapEntities(\"mover\")` wraps into a `MoverEntityHandle` with closed command builders; raw mover components remain engine-managed.")
        .field("id", "EntityId", "")
        .field("position", "Vec3", "Mover position at query time (from the entity's Transform).")
        .field(
            "tags",
            "Vec<String>",
            "The entity's tags at query time. Empty array if untagged.",
        )
        .finish();
    registry
        .register_type("TriggerVolumeEntity")
        .doc("Trigger snapshot that `getMapEntities(\"trigger\")` wraps into a `TriggerVolumeHandle` (`arm`, `disarm`, `on`). Arming and activation phase remain engine-managed.")
        .field("id", "EntityId", "")
        .field("position", "Vec3", "Trigger position at query time (from the entity's Transform).")
        .field(
            "tags",
            "Vec<String>",
            "The entity's tags at query time. Empty array if untagged.",
        )
        .finish();
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_entities::Transform;
    use postretro_entities::components::light::{FalloffKind, LightKind};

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
                    follow_glow: false,
                },
            )
            .unwrap();
            if let Some(t) = tag {
                reg.set_tags(id, vec![t.to_string()]).unwrap();
            }
        }
        (ctx, id)
    }

    fn install_all(registry: &super::PrimitiveRegistry, qjs: &rquickjs::Ctx<'_>) {
        for p in registry.iter() {
            (p.quickjs_installer)(qjs).unwrap();
        }
    }

    fn install_all_lua(registry: &super::PrimitiveRegistry, lua: &mlua::Lua) {
        for p in registry.iter() {
            (p.luau_installer)(lua).unwrap();
        }
    }

    fn registry_for(ctx: ScriptCtx) -> PrimitiveRegistry {
        let mut r = PrimitiveRegistry::new();
        register_light_entity_primitives(&mut r, ctx);
        r
    }

    #[test]
    fn world_query_returns_all_light_bearing_entities() {
        let (ctx, id) = test_ctx_with_light(true, None);
        let handles = collect_light_handles(&ctx, None);
        assert_eq!(handles.len(), 1);
        assert_eq!(handles[0].id, id);
        assert!(handles[0].component.is_dynamic);
    }

    #[test]
    fn world_query_tag_filter_narrows_result() {
        let (ctx, _) = test_ctx_with_light(true, Some("hallway_wave"));
        let other;
        {
            let mut reg = ctx.registry.borrow_mut();
            other = reg.spawn(Transform::default());
            reg.set_component(
                other,
                LightComponent {
                    origin: [5.0, 5.0, 5.0],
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
                    follow_glow: false,
                },
            )
            .unwrap();
        }
        let matched = collect_light_handles(&ctx, Some("hallway_wave"));
        assert_eq!(matched.len(), 1);
        assert_ne!(matched[0].id, other);
    }

    #[test]
    fn world_query_empty_when_no_match() {
        let (ctx, _) = test_ctx_with_light(true, None);
        let handles = collect_light_handles(&ctx, Some("nonexistent_tag"));
        assert!(handles.is_empty());
    }

    #[test]
    fn world_query_snapshot_omits_internal_animated_slot() {
        // Regression: runtime map lights have an assigned compose slot while
        // compiler-time queries run before slot assignment. Exposing it made
        // setupLevel branch differently between the two hosts.
        let (ctx, id) = test_ctx_with_light(false, Some("baked_wave"));
        {
            let mut registry = ctx.registry.borrow_mut();
            let mut component = registry
                .get_component::<LightComponent>(id)
                .expect("fixture light exists")
                .clone();
            component.animated_slot = Some(7);
            registry
                .set_component(id, component)
                .expect("fixture light updates");
        }

        let json = handles_to_json(collect_light_handles(&ctx, Some("baked_wave")));
        assert_eq!(
            json[0]["component"]["animatedSlot"],
            serde_json::Value::Null
        );
        assert!(
            json[0]["component"]
                .as_object()
                .is_some_and(|component| !component.contains_key("animatedSlot"))
        );
    }

    #[test]
    fn world_query_snapshot_omits_engine_internal_radius_animation() {
        // Regression: rejecting radius in setLightAnimation was insufficient because
        // an engine-created impact light still exposed that channel through queries.
        let (ctx, id) = test_ctx_with_light(true, Some("impact_flash"));
        {
            let mut registry = ctx.registry.borrow_mut();
            let mut component = registry
                .get_component::<LightComponent>(id)
                .expect("fixture light exists")
                .clone();
            component.animation = Some(LightAnimation {
                period_ms: 100.0,
                phase: None,
                play_count: Some(1),
                start_active: None,
                brightness: Some(vec![1.0, 0.0]),
                color: None,
                direction: None,
                radius: Some(vec![2.0, 8.0]),
            });
            registry
                .set_component(id, component)
                .expect("fixture light updates");
        }

        let json = handles_to_json(collect_light_handles(&ctx, Some("impact_flash")));
        let animation = json[0]["component"]["animation"]
            .as_object()
            .expect("query retains author-visible animation channels");
        assert!(!animation.contains_key("radius"));
        assert!(animation.contains_key("brightness"));
    }

    #[test]
    fn set_light_animation_updates_registry() {
        let (ctx, id) = test_ctx_with_light(true, None);
        apply_light_animation(
            &ctx,
            id,
            Some(LightAnimation {
                period_ms: 500.0,
                phase: None,
                play_count: None,
                start_active: None,
                brightness: Some(vec![0.1, 0.9]),
                color: None,
                direction: None,
                radius: None,
            }),
        )
        .unwrap();
        let reg = ctx.registry.borrow();
        let light = reg.get_component::<LightComponent>(id).unwrap();
        assert!(light.animation.is_some());
        assert_eq!(light.animation.as_ref().unwrap().period_ms, 500.0);
    }

    #[test]
    fn set_light_animation_null_clears_animation() {
        let (ctx, id) = test_ctx_with_light(true, None);
        apply_light_animation(
            &ctx,
            id,
            Some(LightAnimation {
                period_ms: 500.0,
                phase: None,
                play_count: None,
                start_active: None,
                brightness: Some(vec![0.1, 0.9]),
                color: None,
                direction: None,
                radius: None,
            }),
        )
        .unwrap();
        apply_light_animation(&ctx, id, None).unwrap();
        let reg = ctx.registry.borrow();
        assert!(
            reg.get_component::<LightComponent>(id)
                .unwrap()
                .animation
                .is_none()
        );
    }

    #[test]
    fn set_light_animation_rejects_entity_not_found() {
        let ctx = ScriptCtx::new();
        let bogus = EntityId::from_raw(0x0000_0001);
        let err = apply_light_animation(&ctx, bogus, None).unwrap_err();
        assert!(matches!(err, ScriptError::EntityNotFound(_)));
    }

    #[test]
    fn set_light_animation_rejects_entity_with_no_light_component() {
        let ctx = ScriptCtx::new();
        let id = ctx.registry.borrow_mut().spawn(Transform::default());
        let err = apply_light_animation(&ctx, id, None).unwrap_err();
        assert!(matches!(err, ScriptError::ComponentNotFound { .. }));
    }

    #[test]
    fn set_light_animation_rejects_zero_period() {
        let (ctx, id) = test_ctx_with_light(true, None);
        let err = apply_light_animation(
            &ctx,
            id,
            Some(LightAnimation {
                period_ms: 0.0,
                phase: None,
                play_count: None,
                start_active: None,
                brightness: Some(vec![0.1, 1.0]),
                color: None,
                direction: None,
                radius: None,
            }),
        )
        .unwrap_err();
        assert!(matches!(err, ScriptError::InvalidArgument { .. }));
    }

    #[test]
    fn set_light_animation_rejects_empty_required_channel() {
        let (ctx, id) = test_ctx_with_light(true, None);
        let err = apply_light_animation(
            &ctx,
            id,
            Some(LightAnimation {
                period_ms: 100.0,
                phase: None,
                play_count: None,
                start_active: None,
                brightness: Some(vec![]),
                color: None,
                direction: None,
                radius: None,
            }),
        )
        .unwrap_err();
        assert!(matches!(err, ScriptError::InvalidArgument { .. }));
    }

    /// Brightness animation is valid for a static light because the animated
    /// baked-compose path owns its per-frame radiance.
    #[test]
    fn set_light_animation_accepts_brightness_on_static_script_driven_light() {
        let (ctx, id) = test_ctx_with_light(false, None);
        apply_light_animation(
            &ctx,
            id,
            Some(LightAnimation {
                period_ms: 100.0,
                phase: None,
                play_count: None,
                start_active: None,
                brightness: Some(vec![0.1, 0.9]),
                color: None,
                direction: None,
                radius: None,
            }),
        )
        .expect("brightness-only on a static light must be admitted");
    }

    /// Color animation is valid for a static light because the animated
    /// baked-compose path fuses its per-frame radiance without SH bake drift.
    #[test]
    fn set_light_animation_accepts_color_on_static_light_after_task_1b() {
        let (ctx, id) = test_ctx_with_light(false, None);
        apply_light_animation(
            &ctx,
            id,
            Some(LightAnimation {
                period_ms: 100.0,
                phase: None,
                play_count: None,
                start_active: None,
                brightness: None,
                color: Some(vec![Vec3Lit([1.0, 0.0, 0.0])]),
                direction: None,
                radius: None,
            }),
        )
        .expect("color animation on a static light is admitted post-1b");
    }

    #[test]
    fn set_light_animation_normalizes_phase() {
        let (ctx, id) = test_ctx_with_light(true, None);
        apply_light_animation(
            &ctx,
            id,
            Some(LightAnimation {
                period_ms: 100.0,
                phase: Some(2.75),
                play_count: None,
                start_active: None,
                brightness: Some(vec![0.1, 1.0]),
                color: None,
                direction: None,
                radius: None,
            }),
        )
        .unwrap();
        let reg = ctx.registry.borrow();
        let stored = reg
            .get_component::<LightComponent>(id)
            .unwrap()
            .animation
            .as_ref()
            .unwrap()
            .phase
            .unwrap();
        assert!((stored - 0.75).abs() < 1e-5, "phase: {stored}");
    }

    #[test]
    fn set_light_animation_normalizes_direction_samples() {
        let (ctx, id) = test_ctx_with_light(true, None);
        apply_light_animation(
            &ctx,
            id,
            Some(LightAnimation {
                period_ms: 100.0,
                phase: None,
                play_count: None,
                start_active: None,
                brightness: None,
                color: None,
                direction: Some(vec![Vec3Lit([2.0, 0.0, 0.0]), Vec3Lit([0.0, 3.0, 4.0])]),
                radius: None,
            }),
        )
        .unwrap();
        let reg = ctx.registry.borrow();
        let dirs = reg
            .get_component::<LightComponent>(id)
            .unwrap()
            .animation
            .as_ref()
            .unwrap()
            .direction
            .clone()
            .unwrap();
        let d0 = dirs[0].as_f32_3();
        let d1 = dirs[1].as_f32_3();
        let len0 = (d0[0].powi(2) + d0[1].powi(2) + d0[2].powi(2)).sqrt();
        let len1 = (d1[0].powi(2) + d1[1].powi(2) + d1[2].powi(2)).sqrt();
        assert!((len0 - 1.0).abs() < 1e-5, "dir[0]: {:?}", dirs[0]);
        assert!((len1 - 1.0).abs() < 1e-5, "dir[1]: {:?}", dirs[1]);
    }

    #[test]
    fn set_light_animation_rejects_zero_length_direction() {
        let (ctx, id) = test_ctx_with_light(true, None);
        let err = apply_light_animation(
            &ctx,
            id,
            Some(LightAnimation {
                period_ms: 100.0,
                phase: None,
                play_count: None,
                start_active: None,
                brightness: None,
                color: None,
                direction: Some(vec![Vec3Lit([0.0, 0.0, 0.0])]),
                radius: None,
            }),
        )
        .unwrap_err();
        assert!(matches!(err, ScriptError::InvalidArgument { .. }));
    }

    #[test]
    fn sequenced_set_light_animation_registers_under_expected_name() {
        let ctx = ScriptCtx::new();
        let mut seq_reg = SequencedPrimitiveRegistry::new();
        register_sequenced_light_primitives(&mut seq_reg, ctx);
        assert!(seq_reg.contains("setLightAnimation"));
    }

    #[test]
    fn sequenced_set_light_animation_applies_animation() {
        let (ctx, id) = test_ctx_with_light(true, None);
        let mut seq_reg = SequencedPrimitiveRegistry::new();
        register_sequenced_light_primitives(&mut seq_reg, ctx.clone());

        let handler = seq_reg.get("setLightAnimation").unwrap();
        let args = serde_json::json!({
            "periodMs": 250.0,
            "brightness": [0.0, 1.0],
        });
        handler(id, &args).unwrap();

        let reg = ctx.registry.borrow();
        let stored = reg
            .get_component::<LightComponent>(id)
            .unwrap()
            .animation
            .as_ref()
            .unwrap();
        assert_eq!(stored.period_ms, 250.0);
        assert_eq!(stored.brightness.as_ref().unwrap(), &vec![0.0, 1.0]);
    }

    #[test]
    fn sequenced_set_light_animation_null_clears_animation() {
        let (ctx, id) = test_ctx_with_light(true, None);
        apply_light_animation(
            &ctx,
            id,
            Some(LightAnimation {
                period_ms: 100.0,
                phase: None,
                play_count: None,
                start_active: None,
                brightness: Some(vec![0.0, 1.0]),
                color: None,
                direction: None,
                radius: None,
            }),
        )
        .unwrap();

        let mut seq_reg = SequencedPrimitiveRegistry::new();
        register_sequenced_light_primitives(&mut seq_reg, ctx.clone());
        let handler = seq_reg.get("setLightAnimation").unwrap();
        handler(id, &serde_json::Value::Null).unwrap();

        let reg = ctx.registry.borrow();
        assert!(
            reg.get_component::<LightComponent>(id)
                .unwrap()
                .animation
                .is_none()
        );
    }

    #[test]
    fn sequenced_set_light_animation_rejects_zero_length_direction() {
        let (ctx, id) = test_ctx_with_light(true, None);
        let mut seq_reg = SequencedPrimitiveRegistry::new();
        register_sequenced_light_primitives(&mut seq_reg, ctx.clone());
        let handler = seq_reg.get("setLightAnimation").unwrap();
        let args = serde_json::json!({
            "periodMs": 100.0,
            "direction": [{ "x": 0.0, "y": 0.0, "z": 0.0 }],
        });
        let err = handler(id, &args).unwrap_err();
        assert!(
            matches!(err, SequenceError::InvalidArgument { .. }),
            "got: {err:?}"
        );
    }

    /// Sequenced dispatch uses the same static-light animation contract as the
    /// direct primitive path.
    #[test]
    fn sequenced_set_light_animation_accepts_color_on_static_light_after_task_1b() {
        let (ctx, id) = test_ctx_with_light(false, None);
        let mut seq_reg = SequencedPrimitiveRegistry::new();
        register_sequenced_light_primitives(&mut seq_reg, ctx.clone());
        let handler = seq_reg.get("setLightAnimation").unwrap();
        let args = serde_json::json!({
            "periodMs": 100.0,
            "color": [{ "x": 1.0, "y": 0.0, "z": 0.0 }],
        });
        handler(id, &args).expect("color on static light admitted post-1b");
    }

    #[test]
    fn sequenced_set_light_animation_rejects_malformed_args() {
        let (ctx, id) = test_ctx_with_light(true, None);
        let mut seq_reg = SequencedPrimitiveRegistry::new();
        register_sequenced_light_primitives(&mut seq_reg, ctx.clone());
        let handler = seq_reg.get("setLightAnimation").unwrap();
        let args = serde_json::json!({ "periodMs": "fast" });
        let err = handler(id, &args).unwrap_err();
        assert!(
            matches!(err, SequenceError::InvalidArgument { .. }),
            "got: {err:?}"
        );
    }

    /// A static map light of `kind` with a running brightness pulse, tagged
    /// `sweep_target`, as the bridge installs an animated light.
    fn spawn_kind(ctx: &ScriptCtx, kind: LightKind) -> EntityId {
        let mut reg = ctx.registry.borrow_mut();
        let id = reg.spawn(Transform::default());
        let is_spot = kind == LightKind::Spot;
        reg.set_component(
            id,
            LightComponent {
                origin: [0.0, 3.0, 0.0],
                light_type: kind,
                intensity: 1.0,
                color: [1.0, 1.0, 1.0],
                falloff_model: FalloffKind::InverseSquared,
                falloff_range: 10.0,
                cone_angle_inner: is_spot.then_some(0.2),
                cone_angle_outer: is_spot.then_some(0.5),
                cone_direction: is_spot.then_some([0.0, -1.0, 0.0]),
                is_dynamic: false,
                animated_slot: Some(0),
                follow_transform: false,
                carrier: None,
                animation: Some(LightAnimation {
                    period_ms: 900.0,
                    phase: None,
                    play_count: None,
                    start_active: None,
                    brightness: Some(vec![0.3, 1.0]),
                    color: None,
                    direction: None,
                    radius: None,
                }),
                follow_glow: false,
            },
        )
        .unwrap();
        reg.set_tags(id, vec!["sweep_target".into()]).unwrap();
        id
    }

    fn animation_of(ctx: &ScriptCtx, id: EntityId) -> Option<LightAnimation> {
        ctx.registry
            .borrow()
            .get_component::<LightComponent>(id)
            .unwrap()
            .animation
            .clone()
    }

    /// The wire a `sweep` member step carries.
    fn sweep_args() -> serde_json::Value {
        serde_json::json!({
            "periodMs": 1000.0,
            "direction": [{ "x": 0.0, "y": -1.0, "z": 0.0 }, { "x": 1.0, "y": -1.0, "z": 0.0 }],
        })
    }

    // Acceptance row 42: `sweep` on an area light returns InvalidArgument and
    // leaves the light's animation unchanged, through the member primitive and
    // the sequenced step; `sweep` on a spot light still applies. Brightness and
    // colour still animate an area light.
    #[test]
    fn sweep_on_an_area_light_is_refused_and_a_spot_still_sweeps() {
        let ctx = ScriptCtx::new();
        let area = spawn_kind(&ctx, LightKind::Area);
        let spot = spawn_kind(&ctx, LightKind::Spot);
        let before = animation_of(&ctx, area);
        let sweep: LightAnimation = serde_json::from_value(sweep_args()).unwrap();

        let err = apply_light_animation(&ctx, area, Some(sweep.clone())).unwrap_err();
        assert!(
            matches!(&err, ScriptError::InvalidArgument { reason } if reason.contains("area light")),
            "got: {err:?}"
        );
        assert_eq!(animation_of(&ctx, area), before);

        let mut seq_reg = SequencedPrimitiveRegistry::new();
        register_sequenced_light_primitives(&mut seq_reg, ctx.clone());
        let handler = seq_reg.get("setLightAnimation").unwrap();
        let err = handler(area, &sweep_args()).unwrap_err();
        assert!(
            matches!(err, SequenceError::InvalidArgument { .. }),
            "got: {err:?}"
        );
        assert_eq!(animation_of(&ctx, area), before);

        handler(spot, &sweep_args()).expect("a spot light still sweeps");
        let swept = animation_of(&ctx, spot).unwrap();
        assert_eq!(swept.direction.as_ref().map(Vec::len), Some(2));

        let fade =
            serde_json::json!({ "periodMs": 1000.0, "playCount": 1, "brightness": [1.0, 0.25] });
        handler(area, &fade).expect("an area light fades");
        let colour =
            serde_json::json!({ "periodMs": 1000.0, "color": [{ "x": 1.0, "y": 0.6, "z": 0.1 }] });
        handler(area, &colour).expect("an area light shifts colour");
        assert!(animation_of(&ctx, area).unwrap().color.is_some());
    }

    // Acceptance row 43, handler half (research.md O14): a tagged sweep whose
    // targets are spot S1, area light A and spot S2, in that order, fails
    // naming A and writes none of them; the same sweep over the two spots
    // alone applies to both.
    #[test]
    fn a_tagged_sweep_reaching_an_area_light_writes_no_target() {
        let mut reactions = ReactionPrimitiveRegistry::new();
        register_light_reaction_primitives(&mut reactions);

        let ctx = ScriptCtx::new();
        let s1 = spawn_kind(&ctx, LightKind::Spot);
        let a = spawn_kind(&ctx, LightKind::Area);
        let s2 = spawn_kind(&ctx, LightKind::Spot);
        let before: Vec<_> = [s1, a, s2].map(|id| animation_of(&ctx, id)).into();
        let err = reactions
            .dispatch_tagged(
                "setLightAnimation",
                &mut ctx.registry.borrow_mut(),
                "sweep_target",
                &[s1, a, s2],
                &sweep_args(),
            )
            .unwrap_err();
        let ReactionError::InvalidArgument { reason } = &err;
        assert!(
            reason.contains(&a.to_string()) && reason.contains("area light"),
            "the refusal names the area light: {reason}"
        );
        let after: Vec<_> = [s1, a, s2].map(|id| animation_of(&ctx, id)).into();
        assert_eq!(after, before, "no target changed");

        let applied = reactions
            .dispatch_tagged(
                "setLightAnimation",
                &mut ctx.registry.borrow_mut(),
                "sweep_target",
                &[s1, s2],
                &sweep_args(),
            )
            .expect("a spot-only sweep applies");
        assert!(applied);
        for id in [s1, s2] {
            assert!(animation_of(&ctx, id).unwrap().direction.is_some());
        }
        assert_eq!(animation_of(&ctx, a), before[1]);
    }

    #[test]
    fn set_light_animation_quickjs_and_luau_produce_identical_output() {
        // Cross-runtime parity: same call through QuickJS and Luau must yield
        // bitwise-identical LightAnimation in the registry.
        let (ctx, id) = test_ctx_with_light(true, None);
        let r = registry_for(ctx.clone());

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        let raw = id.to_raw();
        jsctx.with(|qjs| {
            install_all(&r, &qjs);
            let script = format!(
                r#"
                setLightAnimation({raw}, {{
                    periodMs: 500,
                    phase: 0.25,
                    playCount: 4,
                    startActive: false,
                    brightness: [0.1, 1.0, 0.1],
                    color: [{{ x: 1, y: 0, z: 0 }}, {{ x: 0, y: 0, z: 1 }}],
                    direction: null,
                }});
                "#
            );
            let _: () = qjs.eval(script.as_str()).unwrap();
        });
        let from_quickjs = ctx
            .registry
            .borrow()
            .get_component::<LightComponent>(id)
            .unwrap()
            .animation
            .clone()
            .expect("QuickJS set_light_animation must have populated animation");

        apply_light_animation(&ctx, id, None).unwrap();
        assert!(
            ctx.registry
                .borrow()
                .get_component::<LightComponent>(id)
                .unwrap()
                .animation
                .is_none()
        );

        let lua = mlua::Lua::new();
        install_all_lua(&r, &lua);
        lua.load(format!(
            r#"
            setLightAnimation({raw}, {{
                periodMs = 500,
                phase = 0.25,
                playCount = 4,
                startActive = false,
                brightness = {{0.1, 1.0, 0.1}},
                color = {{ {{x=1, y=0, z=0}}, {{x=0, y=0, z=1}} }},
                direction = nil,
            }})
            "#
        ))
        .exec()
        .unwrap();
        let from_luau = ctx
            .registry
            .borrow()
            .get_component::<LightComponent>(id)
            .unwrap()
            .animation
            .clone()
            .expect("Luau set_light_animation must have populated animation");

        assert_eq!(
            from_quickjs, from_luau,
            "QuickJS and Luau must produce identical LightAnimation values for the same input"
        );
    }
}
