//! Reaction primitives for additive engine-owned resources.
//! See: context/lib/scripting.md §10.8 (Additive Resource Grants).

use serde::{Deserialize, Serialize};

use postretro_entities::components::grant::{
    GrantOutcome, grant_health, grant_layer, grant_resource, take_resource,
};
use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::AuthoredHandle;
use postretro_foundation::defense::{DefenseVocabulary, HandleRef};
use postretro_foundation::resources::ResourceVocabulary;
use postretro_scripting_core::reaction_registry::{ReactionError, ReactionPrimitiveRegistry};

/// Register additive resource reaction primitives.
///
/// Registration lives beside the resource wiring rather than under `health`:
/// ammo reserves are a separate engine-owned component and both primitives
/// share the same post-spawn grant chokepoint.
pub(crate) fn register_grant_reactions(registry: &mut ReactionPrimitiveRegistry) {
    registry.register("grantHealth", |registry, targets, args| {
        let parsed: GrantHealthArgs = serde_json::from_value(args.clone()).map_err(|error| {
            ReactionError::InvalidArgument {
                reason: format!("grantHealth: failed to deserialize args: {error}"),
            }
        })?;
        dispatch_health(registry, targets, &parsed)
    });
    registry.register("grantResource", |registry, targets, args| {
        let parsed: ResourceReactionArgs =
            serde_json::from_value(args.clone()).map_err(|error| {
                ReactionError::InvalidArgument {
                    reason: format!("grantResource: failed to deserialize args: {error}"),
                }
            })?;
        dispatch_resource(registry, targets, &parsed, false)
    });
    registry.register("takeResource", |registry, targets, args| {
        let parsed: ResourceReactionArgs =
            serde_json::from_value(args.clone()).map_err(|error| {
                ReactionError::InvalidArgument {
                    reason: format!("takeResource: failed to deserialize args: {error}"),
                }
            })?;
        dispatch_resource(registry, targets, &parsed, true)
    });
    registry.register("grantLayer", |registry, targets, args| {
        let parsed: GrantLayerArgs = serde_json::from_value(args.clone()).map_err(|error| {
            ReactionError::InvalidArgument {
                reason: format!("grantLayer: failed to deserialize args: {error}"),
            }
        })?;
        dispatch_layer(registry, targets, &parsed)
    });
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct GrantHealthArgs {
    pub(crate) amount: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceReactionArgs {
    pub resource: AuthoredHandle,
    pub amount: f32,
}

/// Check `grantResource` / `takeResource` args against the committed
/// `ResourceVocabulary`. Other primitives pass.
pub fn validate_resource_reference_args(
    primitive: &str,
    args: &serde_json::Value,
    vocabulary: &ResourceVocabulary,
) -> Result<(), String> {
    if !matches!(primitive, "grantResource" | "takeResource") {
        return Ok(());
    }
    let parsed: ResourceReactionArgs = serde_json::from_value(args.clone())
        .map_err(|error| format!("{primitive} args: {error}"))?;
    if !parsed.amount.is_finite() {
        return Err(format!("{primitive} `amount` must be a finite number"));
    }
    let field = format!("{primitive}.resource");
    let handle = parsed.resource.handle(&field)?;
    let name = handle.expect_resource()?;
    if vocabulary.index_of(name).is_none() {
        return Err(format!(
            "{primitive} `{name}` is not a registered resource (`{field}`)"
        ));
    }
    Ok(())
}

/// `grantLayer` args: a defense-layer handle and an optional amount. No
/// amount fills to capacity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantLayerArgs {
    pub layer: AuthoredHandle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<f32>,
}

/// Check `grantLayer` args against the committed vocabulary: the handle
/// must name a declared layer. A bad reference drops the reaction at install.
pub fn validate_grant_layer_args(
    args: &serde_json::Value,
    vocabulary: &DefenseVocabulary,
) -> Result<(), String> {
    let parsed: GrantLayerArgs = serde_json::from_value(args.clone())
        .map_err(|error| format!("grantLayer args: {error}"))?;
    if let Some(amount) = parsed.amount
        && !amount.is_finite()
    {
        return Err("grantLayer `amount` must be a finite number".to_string());
    }
    let handle = parsed.layer.handle("grantLayer.layer")?;
    let name = handle.expect_layer()?;
    if !vocabulary.layers.iter().any(|layer| layer == name) {
        return Err(format!(
            "grantLayer `{name}` is not a declared defense layer"
        ));
    }
    Ok(())
}

/// Apply a layer grant to every resolved reaction target.
pub(crate) fn dispatch_layer(
    registry: &mut EntityRegistry,
    targets: &[EntityId],
    args: &GrantLayerArgs,
) -> Result<(), ReactionError> {
    let handle: HandleRef = args
        .layer
        .handle("grantLayer.layer")
        .map_err(|reason| ReactionError::InvalidArgument { reason })?;
    let layer = handle
        .expect_layer()
        .map_err(|reason| ReactionError::InvalidArgument { reason })?
        .to_string();
    if targets.is_empty() {
        log::debug!("[Scripting] grantLayer: empty target set, no-op");
        return Ok(());
    }
    for &target in targets {
        // The chokepoint warns on a skipped target; fan-out continues.
        grant_layer(registry, target, &layer, args.amount);
    }
    Ok(())
}

/// Apply a health grant to every resolved reaction target.
///
/// The grant chokepoint owns all invalid-amount and missing-component warnings.
/// This handler only preserves fan-out flow after a skipped target.
pub(crate) fn dispatch_health(
    registry: &mut EntityRegistry,
    targets: &[EntityId],
    args: &GrantHealthArgs,
) -> Result<(), ReactionError> {
    if targets.is_empty() {
        log::debug!("[Scripting] grantHealth: empty target set, no-op");
        return Ok(());
    }

    for &target in targets {
        match grant_health(registry, target, args.amount) {
            GrantOutcome::Applied
            | GrantOutcome::Unchanged
            | GrantOutcome::SkippedNoComponent
            | GrantOutcome::SkippedInvalidAmount
            | GrantOutcome::SkippedRevive => {}
        }
    }
    Ok(())
}

/// Apply a resource grant or take to every resolved reaction target.
pub(crate) fn dispatch_resource(
    registry: &mut EntityRegistry,
    targets: &[EntityId],
    args: &ResourceReactionArgs,
    take: bool,
) -> Result<(), ReactionError> {
    let verb = if take {
        "takeResource"
    } else {
        "grantResource"
    };
    let field = format!("{verb}.resource");
    let handle: HandleRef = args
        .resource
        .handle(&field)
        .map_err(|reason| ReactionError::InvalidArgument { reason })?;
    let resource = handle
        .expect_resource()
        .map_err(|reason| ReactionError::InvalidArgument { reason })?
        .to_string();
    if targets.is_empty() {
        log::debug!("[Scripting] {verb}: empty target set, no-op");
        return Ok(());
    }

    for &target in targets {
        let outcome = if take {
            take_resource(registry, target, &resource, args.amount)
        } else {
            grant_resource(registry, target, &resource, args.amount)
        };
        match outcome {
            GrantOutcome::Applied
            | GrantOutcome::Unchanged
            | GrantOutcome::SkippedNoComponent
            | GrantOutcome::SkippedInvalidAmount
            | GrantOutcome::SkippedRevive => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use postretro_entities::Transform;
    use postretro_entities::components::ammo_reserve::AmmoReserve;
    use postretro_entities::components::health::HealthComponent;
    use postretro_foundation::resources::{ResourceDeclaration, ResourceVocabulary};
    use postretro_foundation::{HealthDescriptor, NumberOrIr};

    use super::*;

    fn health(registry: &mut EntityRegistry, current: f32) -> EntityId {
        let id = registry.spawn(Transform::default());
        let mut component = HealthComponent::from_descriptor(&HealthDescriptor {
            max: 100.0,
            hitbox: None,
            zone_multipliers: Default::default(),
            ..Default::default()
        });
        component.current = current;
        registry.set_component(id, component).unwrap();
        id
    }

    #[test]
    fn registrar_exposes_grant_and_take_primitives() {
        let mut registry = ReactionPrimitiveRegistry::new();
        register_grant_reactions(&mut registry);
        assert!(registry.contains("grantHealth"));
        assert!(registry.contains("grantResource"));
        assert!(registry.contains("takeResource"));
        assert!(registry.contains("grantLayer"));
        assert!(!registry.contains("grantAmmo"));
    }

    #[test]
    fn grant_layer_args_check_the_handle_against_the_vocabulary() {
        let vocabulary = DefenseVocabulary {
            layers: vec!["shield".to_string()],
            ..Default::default()
        };
        let shield = serde_json::json!({ "kind": "defenseLayer", "name": "shield" });
        for ok in [
            serde_json::json!({ "layer": shield }),
            serde_json::json!({ "layer": shield, "amount": 25.0 }),
        ] {
            assert_eq!(validate_grant_layer_args(&ok, &vocabulary), Ok(()), "{ok}");
        }
        for (bad, expected) in [
            (
                serde_json::json!({ "layer": { "kind": "defenseLayer", "name": "armor" } }),
                "grantLayer `armor` is not a declared defense layer",
            ),
            (
                serde_json::json!({ "layer": { "kind": "damageType", "name": "shock" } }),
                "expected a defense layer handle, got damage type `shock`",
            ),
            (
                serde_json::json!({ "layer": "shield" }),
                "`grantLayer.layer`",
            ),
            (
                serde_json::json!({ "layer": shield, "bonus": 1 }),
                "grantLayer args: unknown field `bonus`",
            ),
        ] {
            let error = validate_grant_layer_args(&bad, &vocabulary).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    }

    #[test]
    fn health_grants_fan_out_and_compose_in_effect_order() {
        let mut registry = EntityRegistry::new();
        let target = health(&mut registry, 10.0);
        let args = GrantHealthArgs { amount: 15.0 };

        dispatch_health(&mut registry, &[target], &args).unwrap();
        dispatch_health(&mut registry, &[target], &args).unwrap();

        assert_eq!(
            registry
                .get_component::<HealthComponent>(target)
                .unwrap()
                .current,
            40.0
        );
    }

    #[test]
    fn skipped_target_does_not_abort_a_sibling_grant_and_logs_only_chokepoint() {
        let mut registry = EntityRegistry::new();
        let bare = registry.spawn(Transform::default());
        let target = health(&mut registry, 10.0);
        let captured = crate::scripting::reactions::log_capture::capture(|| {
            dispatch_health(
                &mut registry,
                &[bare, target],
                &GrantHealthArgs { amount: 20.0 },
            )
            .unwrap();
        });

        assert_eq!(
            registry
                .get_component::<HealthComponent>(target)
                .unwrap()
                .current,
            30.0
        );
        let warnings: Vec<_> = captured
            .iter()
            .filter(|(level, _)| *level == log::Level::Warn)
            .map(|(_, message)| message.clone())
            .collect();
        assert_eq!(
            warnings,
            vec![format!(
                "[Grant] grantHealth: entity {bare} has no HealthComponent; skipping"
            )],
            "the reaction handler must not duplicate chokepoint warnings"
        );
    }

    #[test]
    fn grant_resource_args_check_the_handle_against_the_vocabulary() {
        let vocabulary = ResourceVocabulary {
            resources: vec![ResourceDeclaration {
                name: "shells".to_string(),
                max: NumberOrIr::Literal(50.0),
                refill: None,
            }],
        };
        let shells = serde_json::json!({ "kind": "resource", "name": "shells" });
        for verb in ["grantResource", "takeResource"] {
            assert_eq!(
                validate_resource_reference_args(
                    verb,
                    &serde_json::json!({ "resource": shells, "amount": 8.0 }),
                    &vocabulary,
                ),
                Ok(()),
                "{verb}"
            );
        }
        for (verb, bad, expected) in [
            (
                "grantResource",
                serde_json::json!({ "resource": { "kind": "resource", "name": "plasma" }, "amount": 5.0 }),
                "grantResource `plasma` is not a registered resource",
            ),
            (
                "takeResource",
                serde_json::json!({ "resource": { "kind": "defenseLayer", "name": "shield" }, "amount": 5.0 }),
                "expected a resource handle, got defense layer `shield`",
            ),
            (
                "grantResource",
                serde_json::json!({ "resource": "shells", "amount": 8.0 }),
                "`grantResource.resource`",
            ),
        ] {
            let error = validate_resource_reference_args(verb, &bad, &vocabulary).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    }

    #[test]
    fn resource_grant_and_take_fan_out_and_use_the_shared_chokepoint() {
        let mut registry = EntityRegistry::new();
        let vocab = ResourceVocabulary {
            resources: vec![ResourceDeclaration {
                name: "bulletsLight".to_string(),
                max: NumberOrIr::Literal(20.0),
                refill: None,
            }],
        };
        registry.set_resource_vocabulary(Arc::new(vocab.clone()));
        let bare = registry.spawn(Transform::default());
        let recipient = registry.spawn(Transform::default());
        registry
            .set_component(recipient, AmmoReserve::from_vocabulary(&vocab))
            .unwrap();

        let handle: AuthoredHandle = serde_json::from_value(serde_json::json!({
            "kind": "resource",
            "name": "bulletsLight",
        }))
        .unwrap();

        let captured = crate::scripting::reactions::log_capture::capture(|| {
            dispatch_resource(
                &mut registry,
                &[bare, recipient],
                &ResourceReactionArgs {
                    resource: handle.clone(),
                    amount: 8.9,
                },
                false,
            )
            .unwrap();
        });

        assert_eq!(
            registry
                .get_component::<AmmoReserve>(recipient)
                .unwrap()
                .available("bulletsLight"),
            8
        );
        let warnings: Vec<_> = captured
            .iter()
            .filter(|(level, _)| *level == log::Level::Warn)
            .map(|(_, message)| message.clone())
            .collect();
        assert_eq!(
            warnings,
            vec![format!(
                "[Grant] grantResource: entity {bare} has no AmmoReserve; skipping"
            )]
        );

        dispatch_resource(
            &mut registry,
            &[recipient],
            &ResourceReactionArgs {
                resource: handle,
                amount: 100.0,
            },
            true,
        )
        .unwrap();
        assert_eq!(
            registry
                .get_component::<AmmoReserve>(recipient)
                .unwrap()
                .available("bulletsLight"),
            0
        );
    }

    #[test]
    fn invalid_amount_warns_once_per_target_from_the_chokepoint() {
        let mut registry = EntityRegistry::new();
        let target = health(&mut registry, 10.0);
        let captured = crate::scripting::reactions::log_capture::capture(|| {
            dispatch_health(&mut registry, &[target], &GrantHealthArgs { amount: -1.0 }).unwrap();
        });
        assert_eq!(
            registry
                .get_component::<HealthComponent>(target)
                .unwrap()
                .current,
            10.0
        );
        let warnings: Vec<_> = captured
            .iter()
            .filter(|(level, _)| *level == log::Level::Warn)
            .map(|(_, message)| message.clone())
            .collect();
        assert_eq!(
            warnings,
            vec!["[Grant] grantHealth: amount -1 is negative or non-finite; no-op".to_string()]
        );
    }
}
