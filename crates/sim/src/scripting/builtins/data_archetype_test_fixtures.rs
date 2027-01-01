// Shared `#[cfg(test)]` descriptor/placement builders for the data-archetype
// dispatch path. Lifted out of `data_archetype.rs`'s own `mod tests` so the
// netcode-side agreement test (`netcode::descriptor_class`) can materialize
// entities FROM the same descriptor shapes without reaching back up into the
// scripting tree's private test helpers — and without duplicating the builders
// (which would invite drift). See context/lib/testing_guide.md §4.

use std::collections::{BTreeMap, HashMap};

use glam::Vec3;

use crate::scripting::map_entity::MapEntity;
use postretro_foundation::{BRAIN_TARGET_DISTANCE_INPUT, IrNode, IrValue};
use postretro_scripting_core::data_descriptors::{
    ActionVerb, AttackParams, BehaviorActivityDescriptor, BehaviorGraphDescriptor,
    BehaviorGraphEnvelope, EntityTypeDescriptor, GuardedRow, MotionVerb,
};

/// A `MapEntity` placement with the given classname and raw KVP bag. Origin is a
/// fixed non-zero point so spawned `Transform`s are distinguishable from defaults.
pub fn placement(classname: &str, kvps: &[(&str, &str)]) -> MapEntity {
    let mut kv = HashMap::new();
    for (k, v) in kvps {
        kv.insert((*k).to_string(), (*v).to_string());
    }
    MapEntity {
        map_ordinal: None,
        classname: classname.to_string(),
        origin: Vec3::new(1.0, 2.0, 3.0),
        angles: Vec3::ZERO,
        key_values: kv,
        tags: vec![],
    }
}

/// Build an `EntityTypeDescriptor` carrying only a mesh component. `animated`
/// selects between a stateless mesh (model only) and a two-state animated
/// mesh (`idle` default + `attack`), mirroring the validated descriptor shape
/// the mesh parser produces.
pub fn mesh_descriptor(classname: &str, animated: bool) -> EntityTypeDescriptor {
    use postretro_entities::components::mesh::{AnimationState, InterruptPolicy};

    let (animations, default_state) = if animated {
        let mut states = HashMap::new();
        states.insert(
            "idle".to_string(),
            AnimationState {
                clip: "idle_clip".to_string(),
                looping: true,
                crossfade_ms: 150.0,
                interrupt: InterruptPolicy::Smooth,
                travel_speed: None,
                max_playback_rate: None,
                scale_with_speed: true,
                playback_rate: None,
                clip_index: None,
                glow: None,
            },
        );
        states.insert(
            "attack".to_string(),
            AnimationState {
                clip: "attack_clip".to_string(),
                looping: false,
                crossfade_ms: 0.0,
                interrupt: InterruptPolicy::Snap,
                travel_speed: None,
                max_playback_rate: None,
                scale_with_speed: true,
                playback_rate: None,
                clip_index: None,
                glow: None,
            },
        );
        (states, Some("idle".to_string()))
    } else {
        (HashMap::new(), None)
    };

    EntityTypeDescriptor {
        life_states: None,
        ghost: false,
        faction: None,
        tolerance: None,
        canonical_name: Some(classname.to_string()),
        inventory: None,
        light: None,
        emitter: None,
        npc_movement: None,
        movement: None,
        weapon: None,
        weapon_speed: None,
        touchable: None,
        mesh: Some(postretro_scripting_core::data_descriptors::MeshDescriptor {
            model: "decraniated".to_string(),
            shadow_only: false,
            attachments: Default::default(),
            shadow_bias_scale: 1.0,
            animations,
            default_state,
            locomotion: None,
            mounts: None,
            glow: None,
        }),
        health: None,
        behavior: None,
        equipment: None,
        arms: None,
    }
}

/// Minimal valid `components.behavior` graph over the two animation states
/// [`mesh_descriptor`] declares (`idle` default + `attack`): rest in `idle`
/// until the target closes, then chase-and-attack. `initial`'s animation is the
/// mesh's `defaultState`, so this fixture is also rest-pose consistent
/// (`validate_brain_animation_states`).
/// An attack that swings one quarter-turn strike with the body, its other
/// fields omitted.
pub fn body_strike_attack(damage: f32, reach: f32, cooldown_ms: f32) -> AttackParams {
    serde_json::from_value(serde_json::json!({
        "strike": { "name": "strike", "arc": 90, "reach": reach, "damage": damage },
        "cooldownMs": cooldown_ms,
    }))
    .expect("a strike attack")
}

/// An attack that uses the carried weapon `weapon`, its other fields omitted.
pub fn weapon_attack(weapon: &str) -> AttackParams {
    serde_json::from_value(serde_json::json!({ "weapon": weapon })).expect("a weapon attack")
}

fn sample_behavior_graph() -> BehaviorGraphDescriptor {
    BehaviorGraphDescriptor {
        ai: Default::default(),
        envelope: BehaviorGraphEnvelope {
            rest_exits: Default::default(),
            initial: "idle".to_string(),
            activities: BTreeMap::from([
                (
                    "idle".to_string(),
                    BehaviorActivityDescriptor {
                        pose: None,
                        flinch_to: None,
                        staggered: false,
                        passes: None,
                        sound: None,
                        animation: Some("idle".to_string()),
                        motion: Some(MotionVerb::Hold),
                        action: None,
                        on_enter: None,
                        facing: None,
                        reposition: None,
                        attack_turn: None,
                        speed: None,
                        layers: BTreeMap::new(),
                    },
                ),
                (
                    "attack".to_string(),
                    BehaviorActivityDescriptor {
                        pose: None,
                        flinch_to: None,
                        staggered: false,
                        passes: None,
                        sound: None,
                        animation: Some("attack".to_string()),
                        motion: Some(MotionVerb::ChaseTarget),
                        action: Some(ActionVerb::Attack {
                            name: "claw".to_string(),
                            at: None,
                            at_default: false,
                        }),
                        on_enter: None,
                        facing: None,
                        reposition: None,
                        attack_turn: None,
                        speed: None,
                        layers: BTreeMap::new(),
                    },
                ),
            ]),
            transitions: BTreeMap::from([(
                "idle".to_string(),
                vec![GuardedRow {
                    release_after: None,
                    queue: None,
                    after_moment: false,
                    to: "attack".to_string(),
                    when: IrNode::Le {
                        a: Box::new(IrNode::Input {
                            name: BRAIN_TARGET_DISTANCE_INPUT.to_string(),
                            owner: None,
                        }),
                        b: Box::new(IrNode::Const {
                            value: IrValue::Number(16.0),
                        }),
                    },
                }],
            )]),
        },
        candidate_filter: None,
        retaliation: None,
        patrol: None,
        attacks: BTreeMap::from([("claw".to_string(), body_strike_attack(8.0, 2.0, 1200.0))]),
        engagement_radius: None,
        move_speed: 3.5,
    }
}

/// A behavior-authored enemy descriptor: map-placeable mesh plus a graph that
/// materializes `Brain` and `Agent`.
pub fn behavior_enemy_descriptor(classname: &str) -> EntityTypeDescriptor {
    let mut descriptor = mesh_descriptor(classname, true);
    descriptor.behavior = Some(std::sync::Arc::new(sample_behavior_graph()));
    descriptor
}

/// A lowered stance strike whose release repeats three passes on `state`,
/// its recover on `idle`: the graph a combo's mesh derives its zero-phase
/// loop from.
pub fn repeating_release_graph(state: &str) -> BehaviorGraphDescriptor {
    serde_json::from_value(serde_json::json!({
        "initial": "coil",
        "moveSpeed": 3.0,
        "attacks": { "combo": { "strike": { "name": "strike", "arc": 90, "reach": 2.5, "damage": 5.0 }, "cooldownMs": 2500.0 } },
        "activities": {
            "coil": { "animation": "idle", "motion": "hold", "pose": "coil" },
            "combo_release": {
                "animation": state, "motion": "hold", "attackTurn": "combo",
                "action": { "attack": "combo", "at": "hit", "atDefault": true },
                "flinchTo": "coil", "passes": 3
            },
            "combo_recover": {
                "animation": "idle", "motion": "hold", "attackTurn": "combo",
                "flinchTo": "coil"
            }
        },
        "transitions": {
            "combo_release": [{ "to": "combo_recover", "afterMoment": true }],
            "combo_recover": [{ "to": "coil" }]
        }
    }))
    .expect("the lowered combo deserializes")
}

/// Share the production materializer with fixed-tick equipment tests without
/// widening the runtime factory's module visibility. Only this crate's tests
/// call it, so a `test-support` build leaves it out.
#[cfg(test)]
pub(crate) fn materialize_equipment_fixture(
    registry: &mut postretro_entities::EntityRegistry,
    descriptor: &postretro_entities::EntityTypeDescriptor,
    entity: &super::MapEntity,
    weapons: &std::collections::BTreeSet<String>,
) -> postretro_entities::EntityId {
    super::data_archetype::spawn_descriptor_instance(
        registry,
        descriptor,
        entity,
        false,
        postretro_entities::DescriptorSpawnPath::MapPlacement,
        None,
        weapons,
    )
    .unwrap()
}
