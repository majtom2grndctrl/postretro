//! `updateNpcState` reaction primitive: mutate consequential, authored NPC
//! state on Brain-bearing entities. Tag lookup belongs to the caller: named
//! reactions arrive with Transform-resolved targets, while trigger commands
//! resolve the live Brain-tag set or `npcs` group at fire time.

use serde::{Deserialize, Serialize};

use postretro_entities::components::brain::BrainComponent;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_scripting_core::reaction_registry::{ReactionError, ReactionPrimitiveRegistry};

/// Typed, additive partial for consequential NPC-state updates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdateNpcStateArgs {
    pub(crate) aggro: Option<bool>,
}

/// Apply one partial to one Brain. Callers must select Brain-bearing targets;
/// the defensive missing-component check keeps the shared helper safe if a
/// target disappears between selection and application.
pub(crate) fn apply_update_npc_state_to_brain(
    registry: &mut EntityRegistry,
    entity: EntityId,
    args: &UpdateNpcStateArgs,
) {
    let Ok(mut brain) = registry.get_component::<BrainComponent>(entity).cloned() else {
        return;
    };

    let Some(aggro) = args.aggro else {
        return;
    };
    if brain.aggro_armed != aggro {
        brain.set_aggro_armed(aggro);
        let _ = registry.set_component(entity, brain);
    }
}

/// Register the app-drain arm. Its targets were already resolved through the
/// ordinary Transform query, so retain only Brain-bearing entities here.
pub(crate) fn register_npc_state_reaction_primitives(registry: &mut ReactionPrimitiveRegistry) {
    registry.register("updateNpcState", |registry, targets, args| {
        let args: UpdateNpcStateArgs = serde_json::from_value(args.clone()).map_err(|error| {
            ReactionError::InvalidArgument {
                reason: format!("updateNpcState: failed to deserialize args: {error}"),
            }
        })?;

        let brain_targets: Vec<_> = targets
            .iter()
            .copied()
            .filter(|&entity| registry.get_component::<BrainComponent>(entity).is_ok())
            .collect();
        if brain_targets.is_empty() {
            log::debug!("[Scripting] updateNpcState: empty Brain target set, no-op");
            return Ok(());
        }
        for entity in brain_targets {
            apply_update_npc_state_to_brain(registry, entity, &args);
        }
        Ok(())
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_entities::Transform;

    #[test]
    fn rejects_unknown_argument_keys() {
        let error = serde_json::from_value::<UpdateNpcStateArgs>(serde_json::json!({
            "aggression": true
        }))
        .unwrap_err();
        assert!(error.to_string().contains("unknown field"));
    }

    #[test]
    fn registrar_exposes_npc_state_primitive() {
        let mut reactions = ReactionPrimitiveRegistry::new();
        register_npc_state_reaction_primitives(&mut reactions);
        assert!(reactions.contains("updateNpcState"));
    }

    #[test]
    fn app_drain_filters_non_brain_targets_and_is_idempotent() {
        let mut registry = EntityRegistry::new();
        let non_brain = registry.spawn(Transform::default());
        let brain = registry.spawn(Transform::default());
        registry
            .set_component(
                brain,
                BrainComponent::from_graph(&postretro_foundation::BehaviorGraphDescriptor {
                    ai: Default::default(),
                    knockback: Default::default(),
                    envelope: postretro_foundation::BehaviorGraphEnvelope {
                        rest_exits: Default::default(),
                        initial: "idle".to_string(),
                        activities: std::collections::BTreeMap::from([(
                            "idle".to_string(),
                            postretro_foundation::BehaviorActivityDescriptor {
                                pose: None,
                                flinch_to: None,
                                staggered: false,
                                passes: None,
                                sound: None,
                                animation: Some("idle".to_string()),
                                motion: Some(postretro_foundation::MotionVerb::Hold),
                                action: None,
                                on_enter: None,
                                facing: None,
                                reposition: None,
                                attack_turn: None,
                                speed: None,
                                layers: Default::default(),
                            },
                        )]),
                        transitions: Default::default(),
                    },
                    candidate_filter: None,
                    retaliation: None,
                    patrol: None,
                    attacks: Default::default(),
                    engagement_radius: None,
                    move_speed: 1.0,
                }),
            )
            .unwrap();
        let mut reactions = ReactionPrimitiveRegistry::new();
        register_npc_state_reaction_primitives(&mut reactions);
        let args = serde_json::json!({ "aggro": false });
        assert!(
            reactions
                .dispatch("updateNpcState", &mut registry, &[non_brain, brain], &args,)
                .unwrap()
        );
        assert!(
            reactions
                .dispatch("updateNpcState", &mut registry, &[brain], &args)
                .unwrap()
        );

        assert!(
            !registry
                .get_component::<BrainComponent>(brain)
                .unwrap()
                .aggro_armed
        );
        assert!(registry.get_component::<BrainComponent>(non_brain).is_err());
    }

    // AC 7 (P41, P34): the gate empties its NPC's awareness meters at the
    // close itself, even when it reopens before the NPC next runs.
    #[test]
    fn closing_the_gate_empties_the_awareness_meters_at_the_close() {
        let graph: postretro_foundation::BehaviorGraphDescriptor =
            serde_json::from_value(serde_json::json!({
                "initial": "idle",
                "moveSpeed": 1.0,
                "activities": { "idle": { "animation": "idle", "motion": "hold" } },
                "transitions": {},
            }))
            .unwrap();
        let mut registry = EntityRegistry::new();
        let player = registry.spawn(Transform::default());
        let npc = registry.spawn(Transform::default());
        let mut brain = BrainComponent::from_graph(&graph);
        brain.awareness.record_hit(player, 5.0, 0);
        registry.set_component(npc, brain).unwrap();
        let mut reactions = ReactionPrimitiveRegistry::new();
        register_npc_state_reaction_primitives(&mut reactions);
        let meters = |registry: &EntityRegistry| {
            registry
                .get_component::<BrainComponent>(npc)
                .unwrap()
                .awareness
        };
        reactions
            .dispatch(
                "updateNpcState",
                &mut registry,
                &[npc],
                &serde_json::json!({ "aggro": true }),
            )
            .unwrap();
        assert_eq!(meters(&registry).value(player), 1.0, "opening keeps them");
        for aggro in [false, true] {
            reactions
                .dispatch(
                    "updateNpcState",
                    &mut registry,
                    &[npc],
                    &serde_json::json!({ "aggro": aggro }),
                )
                .unwrap();
            assert!(meters(&registry).is_empty(), "aggro {aggro}");
        }
    }
}
