// `applyDamage` reaction primitive: route a fixed damage amount through the
// contextual health chokepoint for every entity matching the reaction's
// tag. The reaction-driven damage producer outside weapons; death is resolved
// by the next death-sweep pass, never here.
// See: context/lib/scripting.md §10 (Reaction Primitives)

use serde::{Deserialize, Serialize};

use postretro_entities::components::health::{
    DamageContext, DamageProducer, HealthComponent, apply_damage_with_context,
};
use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::DamagePayload;

use postretro_scripting_core::reaction_registry::{ReactionError, ReactionPrimitiveRegistry};

const APPLY_DAMAGE_SOURCE_ID: &str = "script.applyDamage";

pub(crate) fn register_health_reaction_primitives(registry: &mut ReactionPrimitiveRegistry) {
    registry.register("applyDamage", |reg, targets, args| {
        let parsed: ApplyDamageArgs =
            serde_json::from_value(args.clone()).map_err(|e| ReactionError::InvalidArgument {
                reason: format!("applyDamage: failed to deserialize args: {e}"),
            })?;
        dispatch(reg, targets, &parsed)
    });
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyDamageArgs {
    pub amount: f32,
    /// `.damage(amount, { type })`: a damage-type handle. Absent, the hit
    /// deals the mod's default type.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub damage_type: Option<postretro_foundation::AuthoredHandle>,
}

/// Install-time check of an `applyDamage` step's args against the registered
/// vocabulary: known keys only, and a `type` that is a registered damage-type
/// handle. A failure drops that one reaction.
pub fn validate_apply_damage_args(
    args: &serde_json::Value,
    vocabulary: &postretro_foundation::defense::DefenseVocabulary,
) -> Result<(), String> {
    let parsed: ApplyDamageArgs = serde_json::from_value(args.clone())
        .map_err(|error| format!("`.damage` args are invalid: {error}"))?;
    if let Some(handle) = &parsed.damage_type {
        vocabulary.check_damage_type("type", handle)?;
    }
    Ok(())
}

/// Apply `args.amount` of damage to every target via the contextual damage
/// chokepoint.
///
/// Per-dispatch / per-target behavior:
/// - Empty target set → no-op, debug log.
/// - `amount` negative or non-finite → `log::warn!` and no-op for the whole
///   dispatch (healing is out of scope; the chokepoint only ever reduces HP).
/// - A `type` that is not a registered damage type → `log::warn!` and no-op
///   for the whole dispatch (it is not treated as absent, so the default type
///   is not substituted). An absent `type` deals the mod's default type.
/// - Target missing a `Health` component → `log::warn!`, skip (tag matched a
///   non-damageable entity — most likely a tag typo). Other targets still take
///   damage.
///
/// The handler never despawns: a target whose HP reaches zero is resolved by
/// the next death-sweep pass.
pub fn dispatch(
    registry: &mut EntityRegistry,
    targets: &[EntityId],
    args: &ApplyDamageArgs,
) -> Result<(), ReactionError> {
    if targets.is_empty() {
        log::debug!("[Scripting] applyDamage: empty target set, no-op");
        return Ok(());
    }

    if !args.amount.is_finite() || args.amount < 0.0 {
        log::warn!(
            "[Scripting] applyDamage: amount {} is negative or non-finite; no-op (healing is out of scope)",
            args.amount
        );
        return Ok(());
    }

    let damage_type = match &args.damage_type {
        None => None,
        Some(handle) => {
            let name = handle
                .handle("type")
                .ok()
                .and_then(|handle| handle.expect_damage_type().ok().map(str::to_string));
            match registry.damage_type_index(name.as_deref()) {
                Some(index) => Some(index),
                None => {
                    log::warn!(
                        "[Scripting] applyDamage: `type` is not a registered damage type; no-op"
                    );
                    return Ok(());
                }
            }
        }
    };
    let payload = DamagePayload {
        amount: args.amount,
        impulse: glam::Vec3::ZERO,
        damage_type,
    };

    for &id in targets {
        if registry.get_component::<HealthComponent>(id).is_err() {
            log::warn!("[Scripting] applyDamage: entity {id} has no HealthComponent; skipping");
            continue;
        }
        apply_damage_with_context(
            registry,
            id,
            &payload,
            DamageContext {
                source_id: APPLY_DAMAGE_SOURCE_ID.to_string(),
                attacker: None,
                weapon: None,
                zone: None,
                producer: DamageProducer::AppDrain,
                point: None,
                facing: Default::default(),
                attacker_life: None,
                status: None,
                damage_scale: 1.0,
                registers: true,
                stamp: None,
            },
        );
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_entities::Transform;
    use postretro_foundation::HealthDescriptor;

    #[test]
    fn registers_health_primitive_under_expected_name() {
        let mut r = ReactionPrimitiveRegistry::new();
        register_health_reaction_primitives(&mut r);
        assert!(r.contains("applyDamage"));
        assert!(!r.contains("setAnimationState"));
    }

    fn spawn_health(reg: &mut EntityRegistry, max: f32) -> EntityId {
        let id = reg.spawn(Transform::default());
        let health = HealthComponent::from_descriptor(&HealthDescriptor {
            max,
            hitbox: None,
            zone_multipliers: std::collections::HashMap::new(),
            ..Default::default()
        });
        reg.set_component(id, health).unwrap();
        id
    }

    fn hp(reg: &EntityRegistry, id: EntityId) -> f32 {
        reg.get_component::<HealthComponent>(id).unwrap().current
    }

    #[test]
    fn positive_amount_reduces_hp_on_each_target() {
        let mut reg = EntityRegistry::new();
        let a = spawn_health(&mut reg, 100.0);
        let b = spawn_health(&mut reg, 50.0);
        dispatch(
            &mut reg,
            &[a, b],
            &ApplyDamageArgs {
                amount: 25.0,
                damage_type: None,
            },
        )
        .unwrap();
        assert_eq!(hp(&reg, a), 75.0);
        assert_eq!(hp(&reg, b), 25.0);
    }

    #[test]
    fn apply_damage_reaction_marks_impact_dispatch_as_app_drain() {
        let mut reg = EntityRegistry::new();
        let target = spawn_health(&mut reg, 100.0);

        dispatch(
            &mut reg,
            &[target],
            &ApplyDamageArgs {
                amount: 25.0,
                damage_type: None,
            },
        )
        .unwrap();

        let impact_dispatches = reg.take_impact_dispatches();
        assert_eq!(impact_dispatches.len(), 1);
        assert_eq!(impact_dispatches[0].target, target);
        assert_eq!(impact_dispatches[0].source, None);
        assert_eq!(
            impact_dispatches[0].producer,
            DamageProducer::AppDrain,
            "reaction-originated damage must remain observable but policy-gated"
        );
    }

    #[test]
    fn apply_damage_reaction_records_script_source_and_aggregates() {
        let mut reg = EntityRegistry::new();
        let target = spawn_health(&mut reg, 100.0);

        dispatch(
            &mut reg,
            &[target],
            &ApplyDamageArgs {
                amount: 10.0,
                damage_type: None,
            },
        )
        .unwrap();
        dispatch(
            &mut reg,
            &[target],
            &ApplyDamageArgs {
                amount: 15.0,
                damage_type: None,
            },
        )
        .unwrap();

        let health = reg.get_component::<HealthComponent>(target).unwrap();
        let entries = health.contributor_ledger.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].source_id, APPLY_DAMAGE_SOURCE_ID);
        assert_eq!(entries[0].accumulated_damage, 25.0);
        assert_eq!(entries[0].hit_count, 2);
        assert_eq!(entries[0].last_hit_damage, 15.0);
        assert_eq!(entries[0].last_hit_zone, None);
        assert_eq!(entries[0].last_attacker, None);
        assert_eq!(entries[0].last_weapon, None);
    }

    #[test]
    fn target_without_health_is_skipped_others_still_damaged() {
        let mut reg = EntityRegistry::new();
        // Bare entity carries only a Transform — no Health component.
        let bare = reg.spawn(Transform::default());
        let healthy = spawn_health(&mut reg, 100.0);

        let captured = crate::scripting::reactions::log_capture::capture(|| {
            dispatch(
                &mut reg,
                &[bare, healthy],
                &ApplyDamageArgs {
                    amount: 30.0,
                    damage_type: None,
                },
            )
            .unwrap();
        });

        assert_eq!(
            hp(&reg, healthy),
            70.0,
            "the health target still took damage"
        );
        assert!(
            reg.get_component::<HealthComponent>(bare).is_err(),
            "bare entity gained no Health component"
        );
        assert!(
            captured
                .iter()
                .any(|(lvl, msg)| *lvl == log::Level::Warn && msg.contains("no HealthComponent")),
            "expected a warn-level log naming the missing component, got: {captured:?}"
        );
    }

    #[test]
    fn negative_amount_is_a_noop() {
        let mut reg = EntityRegistry::new();
        let id = spawn_health(&mut reg, 100.0);
        let captured = crate::scripting::reactions::log_capture::capture(|| {
            dispatch(
                &mut reg,
                &[id],
                &ApplyDamageArgs {
                    amount: -10.0,
                    damage_type: None,
                },
            )
            .unwrap();
        });
        assert_eq!(hp(&reg, id), 100.0, "no healing, no change");
        assert!(
            captured
                .iter()
                .any(|(lvl, msg)| *lvl == log::Level::Warn && msg.contains("no-op")),
            "expected a warn-level no-op log, got: {captured:?}"
        );
    }

    #[test]
    fn nan_amount_is_a_noop() {
        let mut reg = EntityRegistry::new();
        let id = spawn_health(&mut reg, 100.0);
        dispatch(
            &mut reg,
            &[id],
            &ApplyDamageArgs {
                amount: f32::NAN,
                damage_type: None,
            },
        )
        .unwrap();
        assert_eq!(hp(&reg, id), 100.0);
    }

    #[test]
    fn infinite_amount_is_a_noop() {
        let mut reg = EntityRegistry::new();
        let id = spawn_health(&mut reg, 100.0);
        dispatch(
            &mut reg,
            &[id],
            &ApplyDamageArgs {
                amount: f32::INFINITY,
                damage_type: None,
            },
        )
        .unwrap();
        assert_eq!(hp(&reg, id), 100.0);
    }

    #[test]
    fn empty_target_set_is_a_noop() {
        let mut reg = EntityRegistry::new();
        let id = spawn_health(&mut reg, 100.0);
        dispatch(
            &mut reg,
            &[],
            &ApplyDamageArgs {
                amount: 99.0,
                damage_type: None,
            },
        )
        .unwrap();
        assert_eq!(hp(&reg, id), 100.0);
    }

    #[test]
    fn lethal_amount_floors_at_zero_without_despawn() {
        let mut reg = EntityRegistry::new();
        let id = spawn_health(&mut reg, 40.0);
        dispatch(
            &mut reg,
            &[id],
            &ApplyDamageArgs {
                amount: 999.0,
                damage_type: None,
            },
        )
        .unwrap();
        // Floored at zero by the chokepoint; the entity still exists — death is
        // the next death-sweep pass's job, not the handler's.
        assert_eq!(hp(&reg, id), 0.0);
        assert!(reg.get_component::<HealthComponent>(id).is_ok());
    }

    fn heavy_type(name: &str) -> Option<postretro_foundation::AuthoredHandle> {
        Some(postretro_foundation::AuthoredHandle(
            serde_json::json!({ "kind": "damageType", "name": name }),
        ))
    }

    #[test]
    fn typed_script_damage_scales_by_its_type() {
        let mut reg = EntityRegistry::new();
        reg.set_defense_vocabulary(std::sync::Arc::new(
            postretro_foundation::defense::DefenseVocabulary {
                layers: Vec::new(),
                damage_types: vec![postretro_foundation::defense::DamageTypeDeclaration {
                    name: "heavy".to_string(),
                    matrix: std::collections::BTreeMap::from([(
                        "health".to_string(),
                        postretro_foundation::defense::PoolMultiplier::Scale(2.0),
                    )]),
                }],
                default_damage_type: None,
                statuses: Vec::new(),
            },
        ));
        let a = spawn_health(&mut reg, 100.0);
        dispatch(
            &mut reg,
            &[a],
            &ApplyDamageArgs {
                amount: 10.0,
                damage_type: heavy_type("heavy"),
            },
        )
        .unwrap();
        assert_eq!(hp(&reg, a), 80.0, "heavy is ×2 on health");
        dispatch(
            &mut reg,
            &[a],
            &ApplyDamageArgs {
                amount: 10.0,
                damage_type: heavy_type("missing"),
            },
        )
        .unwrap();
        assert_eq!(hp(&reg, a), 80.0, "an unregistered type deals nothing");
    }

    #[test]
    fn damage_options_with_a_bad_type_or_key_fail_install_validation() {
        let vocabulary = std::sync::Arc::new(postretro_foundation::defense::DefenseVocabulary {
            layers: Vec::new(),
            damage_types: vec![postretro_foundation::defense::DamageTypeDeclaration {
                name: "heavy".to_string(),
                matrix: std::collections::BTreeMap::from([(
                    "health".to_string(),
                    postretro_foundation::defense::PoolMultiplier::Scale(2.0),
                )]),
            }],
            default_damage_type: None,
            statuses: Vec::new(),
        });
        let ok =
            serde_json::json!({ "amount": 5, "type": { "kind": "damageType", "name": "heavy" } });
        assert!(validate_apply_damage_args(&ok, &vocabulary).is_ok());
        assert!(
            validate_apply_damage_args(&serde_json::json!({ "amount": 5 }), &vocabulary).is_ok()
        );
        for bad in [
            serde_json::json!({ "amount": 5, "type": "heavy" }),
            serde_json::json!({ "amount": 5, "type": { "kind": "defenseLayer", "name": "heavy" } }),
            serde_json::json!({ "amount": 5, "type": { "kind": "damageType", "name": "missing" } }),
            serde_json::json!({ "amount": 5, "source": 1 }),
        ] {
            assert!(
                validate_apply_damage_args(&bad, &vocabulary).is_err(),
                "{bad}"
            );
        }
    }
}
